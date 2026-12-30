//! Metal の device の `pipeline_cache_key` で、function constant の値の変更、版の欄の材料、`Wgsl` の入力の欄を
//! 確かめる（TASK-502・TASK-1635 のポインタ）。
//!
//! どの試験も Metal の device に触るので `#[ignore]` を付ける。macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::execution::{
    CacheKey, FunctionConstant, FunctionConstantValue, MslFloatFunctions, MslMathMode,
    PipelineInput,
};
use fandhe_silicon_core::hash::sha256_u64;
use fandhe_silicon_core::wgsl::__BACKEND_MSL_TRANSLATOR_VERSION;
use objc2_foundation::NSProcessInfo;
use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice};

const KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    constant uint N [[function_constant(0)]];\n\
    kernel void k(device uint* out [[buffer(0)]]) { out[0] = N; }\n";

const WGSL: &str = "@group(0) @binding(0) var<storage, read_write> a: array<u32>;\n\
    @compute @workgroup_size(1) fn k(@builtin(global_invocation_id) id: vec3<u32>) { a[id.x] = 1u; }\n\
    @compute @workgroup_size(1) fn m(@builtin(global_invocation_id) id: vec3<u32>) { a[id.x] = 2u; }\n";

/// `WGSL` と 1 文字だけ違う。
const WGSL_ONE_CHAR_CHANGED: &str = "@group(0) @binding(0) var<storage, read_write> a: array<u32>;\n\
    @compute @workgroup_size(1) fn k(@builtin(global_invocation_id) id: vec3<u32>) { a[id.x] = 3u; }\n\
    @compute @workgroup_size(1) fn m(@builtin(global_invocation_id) id: vec3<u32>) { a[id.x] = 2u; }\n";

fn wgsl(source: &'static str, entry_point: &'static str) -> PipelineInput<'static> {
    PipelineInput::Wgsl {
        source,
        entry_point,
    }
}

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

/// 版の欄の期待の値。OS の版の文字列と device 名を NUL でつないだ文字列の `sha256_u64`。
fn expected_version() -> u64 {
    let os_version = NSProcessInfo::processInfo()
        .operatingSystemVersionString()
        .to_string();
    let device_name = MTLCreateSystemDefaultDevice()
        .expect("the default Metal device must exist in this session")
        .name()
        .to_string();
    sha256_u64(format!("{os_version}\0{device_name}").as_bytes())
}

/// function constant の値だけを変えると、`specialization_hash` だけが変わる（ART-39 のポインタ）。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn device_key_changes_only_the_specialization_hash_when_a_constant_value_changes() {
    let device = new_device();
    let compute = device
        .compute()
        .expect("a Metal device must expose compute()");
    let four = [FunctionConstant {
        index: 0,
        value: FunctionConstantValue::U32(4),
    }];
    let five = [FunctionConstant {
        index: 0,
        value: FunctionConstantValue::U32(5),
    }];
    let pairs = [
        (
            PipelineInput::MslSpecialized {
                source: KERNEL,
                entry_point: "k",
                function_constants: &four,
            },
            PipelineInput::MslSpecialized {
                source: KERNEL,
                entry_point: "k",
                function_constants: &five,
            },
        ),
        (
            PipelineInput::MslSpecializedWithOptions {
                source: KERNEL,
                entry_point: "k",
                function_constants: &four,
                math_mode: MslMathMode::Safe,
                float_functions: MslFloatFunctions::Precise,
            },
            PipelineInput::MslSpecializedWithOptions {
                source: KERNEL,
                entry_point: "k",
                function_constants: &five,
                math_mode: MslMathMode::Safe,
                float_functions: MslFloatFunctions::Precise,
            },
        ),
    ];
    for (a, b) in &pairs {
        let ka = compute.pipeline_cache_key(a, false).expect("a");
        let kb = compute.pipeline_cache_key(b, false).expect("b");
        assert_ne!(ka.specialization_hash, kb.specialization_hash, "{a:?}");
        assert_eq!(
            CacheKey {
                specialization_hash: ka.specialization_hash,
                ..kb
            },
            ka,
            "{a:?}"
        );
    }
}

/// 版の 2 つの欄は、2 回呼んで同じで、OS の版の文字列と device 名を NUL でつないだ文字列の `sha256_u64`。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn version_fields_are_stable_and_come_from_the_os_version_and_the_device_name() {
    let device = new_device();
    let compute = device
        .compute()
        .expect("a Metal device must expose compute()");
    let expected = expected_version();
    let constants = [FunctionConstant {
        index: 0,
        value: FunctionConstantValue::U32(4),
    }];
    let inputs = [
        PipelineInput::Msl {
            source: KERNEL,
            entry_point: "k",
        },
        PipelineInput::MslSpecialized {
            source: KERNEL,
            entry_point: "k",
            function_constants: &constants,
        },
        PipelineInput::MslWithOptions {
            source: KERNEL,
            entry_point: "k",
            math_mode: MslMathMode::Safe,
        },
        PipelineInput::MslSpecializedWithOptions {
            source: KERNEL,
            entry_point: "k",
            function_constants: &constants,
            math_mode: MslMathMode::Fast,
            float_functions: MslFloatFunctions::Fast,
        },
    ];
    for input in &inputs {
        let a = compute.pipeline_cache_key(input, false).expect("a");
        let b = compute.pipeline_cache_key(input, false).expect("b");
        assert_eq!(a, b, "{input:?}");
        assert_eq!(a.compiler_version, expected, "{input:?}");
        assert_eq!(a.driver_version, Some(expected), "{input:?}");
    }
}

/// `Wgsl` の入力のキーは、2 回呼んで同じで、欄が期待の値になる（TASK-1635 のポインタ）。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn wgsl_key_is_stable_and_has_the_expected_fields() {
    let device = new_device();
    let compute = device
        .compute()
        .expect("a Metal device must expose compute()");
    let expected = expected_version();
    let input = wgsl(WGSL, "k");
    for bounds_checked in [false, true] {
        let a = compute
            .pipeline_cache_key(&input, bounds_checked)
            .expect("a");
        let b = compute
            .pipeline_cache_key(&input, bounds_checked)
            .expect("b");
        assert_eq!(a, b);
        assert_eq!(a.compiler_id, "wgsl-msl");
        assert_eq!(a.compiler_version, __BACKEND_MSL_TRANSLATOR_VERSION);
        assert_eq!(a.target, "metal-msl");
        assert_eq!(a.bounds_checked, bounds_checked);
        assert_eq!(a.driver_version, Some(expected));
    }
}

/// ソースの 1 文字・入口の名前・`bounds_checked` を 1 つずつ変えると、対応する欄だけが変わる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn wgsl_key_changes_only_the_changed_field() {
    let device = new_device();
    let compute = device
        .compute()
        .expect("a Metal device must expose compute()");
    let key = |source, entry_point, bounds_checked| {
        compute
            .pipeline_cache_key(&wgsl(source, entry_point), bounds_checked)
            .expect("a Wgsl input must have a key")
    };
    let base = key(WGSL, "k", false);

    let source = key(WGSL_ONE_CHAR_CHANGED, "k", false);
    assert_ne!(source.source_hash, base.source_hash);
    assert_eq!(
        CacheKey {
            source_hash: base.source_hash,
            ..source
        },
        base
    );

    let entry = key(WGSL, "m", false);
    assert_ne!(entry.specialization_hash, base.specialization_hash);
    assert_eq!(
        CacheKey {
            specialization_hash: base.specialization_hash,
            ..entry
        },
        base
    );

    let bounds = key(WGSL, "k", true);
    assert_ne!(bounds.bounds_checked, base.bounds_checked);
    assert_eq!(
        CacheKey {
            bounds_checked: base.bounds_checked,
            ..bounds
        },
        base
    );
}
