//! `enable` と `requires` の受理と拒否を、同じ Metal の device の問合せと照らす試験（TASK-1639）。
//!
//! どの試験も Metal の device に触るので `#[ignore]` を付ける。macOS 以外ではこのファイルは 0 件になる。
//! パイプラインは作るだけで投入しない。出力するのは名前・機能・段階・理由・結果だけ。

#![cfg(target_os = "macos")]

mod wgsl_extension_sources;

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::{
    API_INSTANCE_WGSL_LANGUAGE_FEATURES, BackendKind, CUSTOM_PORT_AVAILABLE, Capabilities,
    CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineInput};
use fandhe_silicon_core::wgsl::{BindingArrayElement, REQUIRES_NAMES, enable_features};
use wgsl_extension_sources::{
    BINDING_ARRAY_SOURCES, ENABLE_SOURCES, ENTRY, REACHED_BINDING_ARRAY_SOURCES, REQUIRES_ACCEPTED,
    REQUIRES_REFUSED, binding_array_position, insufficient_reason, requires_source,
};

/// 指示を持たず、storage のバッファ 1 つを使うソース。
const PLAIN_SOURCE: &str = "@group(0) @binding(0) var<storage, read_write> a: array<u32>;\n\
    @compute @workgroup_size(1) fn k(@builtin(global_invocation_id) id: vec3<u32>) { a[id.x] = 1u; }";

fn new_device() -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn compute_ops(device: &dyn Device) -> &dyn ComputeOps {
    device
        .compute()
        .expect("a Metal device must expose compute()")
}

/// `source` からパイプラインを作り、成果物はすぐ捨てる。
fn create(compute: &dyn ComputeOps, source: &str, layout: Vec<u32>) -> Result<(), ContractError> {
    let input = PipelineInput::Wgsl {
        source,
        entry_point: ENTRY,
    };
    compute
        .create_pipeline(input, &BindingLayout::new(layout))
        .map(drop)
}

fn features(name: &str) -> &'static [FeatureId] {
    enable_features(name).expect("an enable name")
}

fn is_enough(level: CapabilityLevel) -> bool {
    !matches!(
        level,
        CapabilityLevel::S0 | CapabilityLevel::S1 | CapabilityLevel::Unsupported
    )
}

/// 問合せの値から期待する、拒否の `reason` の全文。`None` は能力では拒否しない。
///
/// 指示をソースの順に照らし、全部通れば `element` の変数が要る機能を順に照らす。
fn expected_refusal<C: Capabilities + ?Sized>(
    caps: &C,
    source: &str,
    element: Option<BindingArrayElement>,
) -> Option<String> {
    for (index, line) in source.lines().enumerate() {
        let Some(name) = line
            .strip_prefix("enable ")
            .and_then(|rest| rest.strip_suffix(';'))
        else {
            continue;
        };
        let seen: Vec<(FeatureId, CapabilityQuery)> = features(name)
            .iter()
            .map(|&key| (key, caps.query_ex(key)))
            .collect();
        if !seen.iter().any(|(_, query)| is_enough(query.level)) {
            return Some(insufficient_reason((index + 1, 8), name, &seen));
        }
    }
    element?.required_features().iter().find_map(|&key| {
        let query = caps.query_ex(key);
        (!is_enough(query.level)).then(|| {
            insufficient_reason(
                binding_array_position(source),
                "wgpu_binding_array",
                &[(key, query)],
            )
        })
    })
}

/// `keys` の問合せの値の、出力の綴り。
fn describe_queries(device: &dyn Device, keys: &[FeatureId]) -> String {
    let shown: Vec<String> = keys
        .iter()
        .map(|&key| {
            let query = device.query_ex(key);
            let name = key.0.strip_prefix("feature:").unwrap_or(key.0);
            match query.unsupported_reason {
                Some(reason) => format!("{name}={:?}({reason:?})", query.level),
                None => format!("{name}={:?}", query.level),
            }
        })
        .collect();
    shown.join(", ")
}

fn describe_result(result: &Result<(), ContractError>) -> String {
    match result {
        Ok(()) => "ok".to_string(),
        Err(ContractError::ArtifactRejected { kind, reason }) => format!("{kind}: {reason}"),
        Err(other) => format!("{other:?}"),
    }
}

fn wgsl_rejected(reason: String) -> Result<(), ContractError> {
    Err(ContractError::ArtifactRejected {
        kind: "wgsl",
        reason,
    })
}

fn assert_fourteen_names(mut names: Vec<&str>) {
    assert_eq!(names.len(), 14);
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), 14);
}

// TASK-1639: 宣言だけのソースの受理と拒否は、同じ device の問合せの値で決まる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn enable_declarations_follow_the_device_query() {
    let device = new_device();
    let device = device.as_ref();
    let compute = compute_ops(device);
    let mut names = Vec::new();
    let mut mismatches = Vec::new();
    for entry in &ENABLE_SOURCES {
        let source = entry.declaration();
        let result = create(compute, &source, vec![]);
        println!(
            "name={} query={} result={}",
            entry.name,
            describe_queries(device, features(entry.name)),
            describe_result(&result)
        );
        let expected = expected_refusal(device, &source, None).map_or(Ok(()), wgsl_rejected);
        if result != expected {
            mismatches.push(format!("{}: expected {expected:?}", entry.name));
        }
        names.push(entry.name);
    }
    assert_fourteen_names(names);
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

// TASK-1639: 機能を使うソースは、能力が足りなければ問合せどおりの拒否になり、足りれば能力では拒否されない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn enable_usages_follow_the_device_query() {
    let device = new_device();
    let device = device.as_ref();
    let compute = compute_ops(device);
    let mut mismatches = Vec::new();
    let mut check = |name: &str, source: &str, element: Option<BindingArrayElement>| {
        let result = create(compute, source, vec![]);
        let mut keys = features(name).to_vec();
        if let Some(element) = element {
            keys.extend(
                element
                    .required_features()
                    .iter()
                    .filter(|key| !features(name).contains(key)),
            );
        }
        println!(
            "name={name} element={element:?} query={} result={}",
            describe_queries(device, &keys),
            describe_result(&result)
        );
        match expected_refusal(device, source, element) {
            Some(reason) => {
                let expected = wgsl_rejected(reason);
                if result != expected {
                    mismatches.push(format!("{name} {element:?}: expected {expected:?}"));
                }
            }
            // 能力が足りるときは、変換が断ることだけを許す。
            None => {
                if !matches!(
                    result,
                    Ok(())
                        | Err(ContractError::ArtifactRejected {
                            kind: "wgsl-translate",
                            ..
                        })
                ) {
                    mismatches.push(format!("{name} {element:?}: expected ok or wgsl-translate"));
                }
            }
        }
    };
    let mut names = Vec::new();
    for entry in &ENABLE_SOURCES {
        let element =
            (entry.name == "wgpu_binding_array").then_some(BindingArrayElement::SampledTexture);
        check(entry.name, &entry.usage(), element);
        names.push(entry.name);
    }
    for (element, source) in BINDING_ARRAY_SOURCES {
        check("wgpu_binding_array", source, Some(element));
    }
    assert_fourteen_names(names);
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

// TASK-1639: 届く `binding_array` は、要素の機能が足りなければ機能名つきの拒否、足りれば `Unsupported`。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn reached_binding_arrays_follow_the_device_query() {
    let device = new_device();
    let device = device.as_ref();
    let compute = compute_ops(device);
    let mut mismatches = Vec::new();
    for (element, source) in REACHED_BINDING_ARRAY_SOURCES {
        let result = create(compute, source, vec![]);
        println!(
            "element={element:?} query={} result={}",
            describe_queries(device, element.required_features()),
            describe_result(&result)
        );
        let short = element.required_features().iter().find_map(|&key| {
            let query = device.query_ex(key);
            (!is_enough(query.level)).then(|| {
                insufficient_reason(
                    binding_array_position(source),
                    "wgpu_binding_array",
                    &[(key, query)],
                )
            })
        });
        let expected = short.map_or(
            Err(ContractError::Unsupported {
                op: "create_pipeline",
                backend: BackendKind::Metal,
            }),
            wgsl_rejected,
        );
        if result != expected {
            mismatches.push(format!("{element:?}: expected {expected:?}"));
        }
    }
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

// TASK-1639: `requires` の名前は、集合にあるものだけを受理する。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn requires_names_are_accepted_or_refused() {
    let device = new_device();
    let device = device.as_ref();
    let compute = compute_ops(device);
    assert_eq!(REQUIRES_ACCEPTED, REQUIRES_NAMES);
    let accepted = REQUIRES_ACCEPTED.map(|name| (name, Ok(())));
    let refused = REQUIRES_REFUSED.map(|name| {
        let reason = format!("1:10: requires name not in the supported set: {name}");
        (name, wgsl_rejected(reason))
    });
    let mut mismatches = Vec::new();
    for (name, expected) in accepted.into_iter().chain(refused) {
        let result = create(compute, &requires_source(name), vec![]);
        println!("name={name} result={}", describe_result(&result));
        if result != expected {
            mismatches.push(format!("{name}: expected {expected:?}"));
        }
    }
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

// TASK-153: 言語機能の答えは、同じ device の `requires` の受理と拒否に一致する。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_language_features_match_create_pipeline() {
    let device = new_device();
    let device = device.as_ref();
    let compute = compute_ops(device);
    assert_eq!(
        device.query_ex(API_INSTANCE_WGSL_LANGUAGE_FEATURES),
        CUSTOM_PORT_AVAILABLE
    );
    let features = device.wgsl_language_features();
    assert_eq!(features, REQUIRES_ACCEPTED);
    let mut mismatches = Vec::new();
    for name in REQUIRES_ACCEPTED.iter().chain(&REQUIRES_REFUSED) {
        let result = create(compute, &requires_source(name), vec![]);
        println!("name={name} result={}", describe_result(&result));
        if result.is_ok() != features.contains(name) {
            mismatches.push(format!("{name}: {result:?}"));
        }
    }
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

// TASK-1639: 同じ入力は、同じ問合せの値と同じ結果になる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_same_input_returns_the_same_result() {
    let device = new_device();
    let device = device.as_ref();
    let compute = compute_ops(device);
    let mut sources: Vec<String> = ENABLE_SOURCES
        .iter()
        .flat_map(|entry| [entry.declaration(), entry.usage()])
        .collect();
    sources.extend(BINDING_ARRAY_SOURCES.map(|(_, source)| source.to_string()));
    sources.extend(REACHED_BINDING_ARRAY_SOURCES.map(|(_, source)| source.to_string()));
    sources.extend(
        REQUIRES_ACCEPTED
            .iter()
            .chain(&REQUIRES_REFUSED)
            .map(|name| requires_source(name)),
    );
    let mut mismatches = Vec::new();
    for source in &sources {
        let first = create(compute, source, vec![]);
        let second = create(compute, source, vec![]);
        if first != second {
            mismatches.push(format!("{source:?}: {first:?} then {second:?}"));
        }
    }
    for entry in &ENABLE_SOURCES {
        for &key in features(entry.name) {
            if device.query_ex(key) != device.query_ex(key) {
                mismatches.push(format!("{}: the query changed", key.0));
            }
        }
    }
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

// TASK-1639: 拒否の後も、同じ device で指示の無いソースからパイプラインを作れる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_refusal_leaves_the_device_usable() {
    let device = new_device();
    let device = device.as_ref();
    let compute = compute_ops(device);
    let refused = create(compute, &requires_source(REQUIRES_REFUSED[0]), vec![]);
    assert!(refused.is_err(), "a requires name outside the set passed");
    // 能力が足りない `enable` がある device では、その拒否の後も確かめる。
    let short = ENABLE_SOURCES
        .iter()
        .map(|entry| entry.declaration())
        .find(|source| expected_refusal(device, source, None).is_some());
    if let Some(source) = short {
        assert!(
            create(compute, &source, vec![]).is_err(),
            "{source:?} passed"
        );
    }
    assert_eq!(create(compute, PLAIN_SOURCE, vec![0]), Ok(()));
}
