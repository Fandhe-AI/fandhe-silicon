//! 検証の層の転送の公開テスト（TASK-1563 のポインタのみ）。
//!
//! 全 method を自分で持つ試験用の device を `ValidationLayer` で包み、`Capabilities`・`Device` の全 method が
//! 中の同じ method へ渡ること、値が変わらないこと、`destroy` が中へ届くこと、包みを外せることを確かめる。機材には触れない。

mod scoped_device;

use fandhe_silicon_core::capability::{BackendKind, Capabilities, CapabilityLevel, FeatureId};
use fandhe_silicon_core::device::{Device, DeviceOwnership, as_custom};
use fandhe_silicon_core::validation_layer::ValidationLayer;

use scoped_device::{Counted, Ports};

/// 空白と改行を除いた文字列。
fn squeeze(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// `src` の中の `impl <trait_name> for <ty> { ... }` の本文を返す。
fn impl_body<'a>(src: &'a str, trait_name: &str, ty: &str) -> &'a str {
    let head = format!("impl {trait_name} for {ty} {{");
    let start = src.find(&head).expect("impl block") + head.len();
    let rest = &src[start..];
    let end = rest.find("\n}\n").expect("end of impl");
    &rest[..end]
}

/// `src` の `trait <name> ... { ... }` の中で宣言された method の名前を並べる。
fn declared_methods(src: &str, trait_name: &str) -> Vec<String> {
    let start = src
        .find(&format!("pub trait {trait_name}"))
        .expect("trait decl");
    let rest = &src[start..];
    let body_start = rest.find('{').unwrap();
    let rest = &rest[body_start..];
    let mut names = Vec::new();
    for line in rest.lines().skip(1) {
        if line.starts_with('}') {
            break;
        }
        let Some(tail) = line.strip_prefix("    fn ") else {
            continue;
        };
        let end = tail.find(['(', '<']).expect("method name end");
        names.push(tail[..end].to_string());
    }
    names
}

// DEV-174
#[test]
fn every_declared_method_is_forwarded() {
    let wrapper = include_str!("../src/validation_layer.rs");
    let traits = [
        ("Device", include_str!("../src/device.rs")),
        ("Capabilities", include_str!("../src/capability.rs")),
    ];
    for (name, src) in traits {
        let squeezed = squeeze(impl_body(wrapper, name, "ValidationLayer"));
        let methods = declared_methods(src, name);
        assert!(!methods.is_empty(), "no methods found in {name}");
        let mut distinct = methods.clone();
        distinct.dedup();
        for method in &distinct {
            let expected = methods.iter().filter(|m| *m == method).count();
            let wrapped = squeezed.matches(&format!("fn{method}(")).count()
                + squeezed.matches(&format!("fn{method}<")).count();
            assert_eq!(wrapped, expected, "{name}::{method} version count");
            // `destroy` は `self` を消費するので、取り出した欄から呼ぶ。
            let reaches = squeezed.contains(&format!("self.inner.{method}("))
                || (method == "destroy" && squeezed.contains("inner.destroy("));
            assert!(reaches, "{name}::{method} does not reach the inner method");
        }
    }
}

// DEV-173
#[test]
fn optional_ports_follow_the_inner_device() {
    let (inner, _, _) = Counted::new(None);
    let device = ValidationLayer::new(Box::new(inner));
    assert!(device.compute().is_some());
    assert!(device.textures().is_some());
    assert!(device.query_sets().is_some());
    #[cfg(feature = "ext-interop")]
    assert!(device.external_interop().is_some());
    #[cfg(feature = "native-blocking-wait")]
    assert!(device.native_kernels().is_some());
    #[cfg(feature = "graphics")]
    assert!(device.graphics().is_some());

    let (inner, _, _) = Counted::with_ports(None, Ports::Nothing);
    let device = ValidationLayer::new(Box::new(inner));
    assert!(device.compute().is_none());
    assert!(device.textures().is_none());
    assert!(device.query_sets().is_none());
    #[cfg(feature = "ext-interop")]
    assert!(device.external_interop().is_none());
    #[cfg(feature = "native-blocking-wait")]
    assert!(device.native_kernels().is_none());
    #[cfg(feature = "graphics")]
    assert!(device.graphics().is_none());
}

// DEV-173
#[test]
fn hook_ports_follow_the_inner_device() {
    for hooks in [false, true] {
        let (mut inner, _, _) = Counted::new(None);
        inner.hooks = hooks;
        let device = ValidationLayer::new(Box::new(inner));
        #[cfg(feature = "fault-injection")]
        assert_eq!(device.fault_hooks().is_some(), hooks);
        #[cfg(feature = "artifact-inspection")]
        assert_eq!(device.artifact_hooks().is_some(), hooks);
        let _ = &device;
    }
}

// DEV-173
#[test]
fn identity_and_capability_values_are_unchanged() {
    let (inner, _, gets) = Counted::new(None);
    let device = ValidationLayer::new(Box::new(inner));
    assert_eq!(device.backend(), BackendKind::Vulkan);
    assert_eq!(device.generation(), 7);
    assert!(matches!(device.ownership(), DeviceOwnership::Shared));
    assert_eq!(device.diagnostics().adapter_name, "counted-adapter");
    assert_eq!(device.query(FeatureId("k")), CapabilityLevel::S1);
    assert_eq!(device.limits().max_buffer_bytes, 1 << 20);
    assert!(gets.borrow().contains(&"backend"));
    #[cfg(feature = "ext-interop")]
    assert_eq!(
        device.physical_gpu_id().map(|id| id.device_uuid),
        Some([3; 16])
    );
}

// DEV-173
#[test]
fn destroy_reaches_the_inner_device() {
    let (inner, ops, _) = Counted::new(None);
    let device = ValidationLayer::new(Box::new(inner));
    Box::new(device).destroy();
    assert_eq!(*ops.borrow(), vec!["destroy"]);
}

// DEV-173
#[test]
fn inner_and_into_inner_return_the_wrapped_device() {
    let (inner, _, _) = Counted::new(None);
    let layer = ValidationLayer::new(Box::new(inner));
    assert!(as_custom::<Counted>(layer.inner()).is_some());
    let device = layer.into_inner();
    assert!(as_custom::<Counted>(&*device).is_some());
}
