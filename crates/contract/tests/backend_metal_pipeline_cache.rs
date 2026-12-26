//! 公開の口から見える Metal のパイプラインのキャッシュの確認（TASK-506）。
//!
//! device に触る試験は `#[ignore]` を付ける。device に触らない試験は device なしで通る。
//! macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, PipelineHandle, PipelineInput};
use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::pipeline_cache::{
    CreationReport, PipelineCacheDescriptor, PipelineCacheHandle, PipelineCacheOps,
    PipelineCreationOptions,
};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// 一時の置き場の数を数える試験があるので、書き出す試験は 1 つずつ流す。
static SERIAL: Mutex<()> = Mutex::new(());

const SOURCE: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void one(device uint* out [[buffer(0)]]) { out[0] = 1u; }\n\
    kernel void two(device uint* out [[buffer(0)]]) { out[0] = 2u; }\n";

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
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

fn new_cache(device: &dyn Device) -> PipelineCacheHandle {
    device
        .pipeline_caches()
        .expect("pipeline_caches")
        .create_cache(&PipelineCacheDescriptor::new())
        .expect("create_cache")
}

fn create(
    device: &dyn Device,
    source: &str,
    entry_point: &str,
    cache: Option<&PipelineCacheHandle>,
) -> Result<(PipelineHandle, CreationReport), ContractError> {
    let mut options = PipelineCreationOptions::new();
    options.cache = cache;
    device.compute().expect("compute").create_pipeline_reported(
        PipelineInput::Msl {
            source,
            entry_point,
        },
        &BindingLayout::new(vec![0]),
        &options,
    )
}

fn data(device: &dyn Device, cache: &mut PipelineCacheHandle) -> Result<Vec<u8>, ContractError> {
    device
        .pipeline_caches()
        .expect("pipeline_caches")
        .pipeline_cache_data(cache)
}

/// 封筒の頭部を照らし、データを返す。
fn opened(sealed: &[u8]) -> &[u8] {
    let (header, data) = sealed.split_at(88);
    assert_eq!(&header[..8], b"FSPCACHE");
    assert_eq!(header[8..12], 1_u32.to_le_bytes());
    assert_eq!(header[12..16], 1_u32.to_le_bytes());
    assert_eq!(header[48..56], (data.len() as u64).to_le_bytes());
    assert_eq!(header[56..88], sha256_bytes(data));
    assert!(!data.is_empty());
    data
}

/// このプロセスが作った一時の置き場の数。
fn scratch_count() -> usize {
    let prefix = format!("fandhe-silicon-cache-{}-", std::process::id());
    std::fs::read_dir(std::env::temp_dir())
        .expect("temp dir")
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
        .count()
}

#[test]
fn the_entry_path_compiles_without_a_device() {
    fn reach(d: &dyn Device) -> Option<&dyn PipelineCacheOps> {
        d.pipeline_caches()
    }
    let _: fn(&dyn Device) -> Option<&dyn PipelineCacheOps> = reach;
}

#[test]
#[ignore = "requires a Metal device"]
fn data_is_enveloped_and_leaves_no_temporary_directory() {
    let _serial = serial();
    let device = new_device();
    let mut desc = PipelineCacheDescriptor::new();
    desc.label = Some("shaders");
    let mut cache = device
        .pipeline_caches()
        .expect("pipeline_caches")
        .create_cache(&desc)
        .expect("create_cache");
    let (_, report) = create(device.as_ref(), SOURCE, "one", Some(&cache)).expect("create");
    assert_eq!(report, CreationReport::new());
    let first = data(device.as_ref(), &mut cache).expect("data");
    opened(&first);
    // 取り出した後も同じ入れ物で作れ、もう 1 度取り出せる。識別は変わらない。
    create(device.as_ref(), SOURCE, "two", Some(&cache)).expect("create after data");
    let second = data(device.as_ref(), &mut cache).expect("data again");
    opened(&second);
    assert_eq!(first[16..48], second[16..48]);
    assert_eq!(scratch_count(), 0);
}

/// 何も足していない入れ物の取り出しは、封筒の付いた列か `BackendFailure` のどちらか。どちらでも置き場を残さない。
#[test]
#[ignore = "requires a Metal device"]
fn data_of_an_empty_cache_is_enveloped_or_a_backend_failure() {
    let _serial = serial();
    let device = new_device();
    let mut cache = new_cache(device.as_ref());
    match data(device.as_ref(), &mut cache) {
        Ok(sealed) => println!("empty cache: {} bytes", opened(&sealed).len()),
        Err(e @ ContractError::BackendFailure { .. }) => println!("empty cache: {e}"),
        Err(e) => panic!("unexpected error: {e:?}"),
    }
    assert_eq!(scratch_count(), 0);
}

#[test]
#[ignore = "requires a Metal device"]
fn a_cache_of_another_device_is_a_device_mismatch() {
    let _serial = serial();
    let owner = new_device();
    let other = new_device();
    let mut cache = new_cache(owner.as_ref());
    assert_eq!(
        create(other.as_ref(), SOURCE, "one", Some(&cache)).map(|_| ()),
        Err(ContractError::DeviceMismatch)
    );
    // 入力が通らない形でも、入れ物の照らしが先。
    assert_eq!(
        create(other.as_ref(), "not msl", "one", Some(&cache)).map(|_| ()),
        Err(ContractError::DeviceMismatch)
    );
    assert_eq!(
        data(other.as_ref(), &mut cache),
        Err(ContractError::DeviceMismatch)
    );
    create(owner.as_ref(), SOURCE, "one", Some(&cache)).expect("the owner still works");
}

/// 入れ物の有無で、入力の拒否の値は変わらない。
#[test]
#[ignore = "requires a Metal device"]
fn a_cache_does_not_change_how_inputs_are_refused() {
    let device = new_device();
    let cache = new_cache(device.as_ref());
    for (source, entry_point) in [(SOURCE, "missing"), (SOURCE, "o\0ne")] {
        let without = create(device.as_ref(), source, entry_point, None).map(|_| ());
        assert!(without.is_err());
        assert_eq!(
            create(device.as_ref(), source, entry_point, Some(&cache)).map(|_| ()),
            without
        );
    }
}

#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a Metal device"]
fn a_simulated_loss_refuses_every_cache_operation() {
    let device = new_device();
    let mut cache = new_cache(device.as_ref());
    device
        .fault_hooks()
        .expect("fault_hooks")
        .simulate_device_lost(fandhe_silicon_core::error::DeviceLostReason::Unknown)
        .expect("simulate_device_lost");
    let generation = device.generation();
    let lost = || ContractError::DeviceLost { generation };
    assert_eq!(
        device
            .pipeline_caches()
            .expect("pipeline_caches")
            .create_cache(&PipelineCacheDescriptor::new())
            .map(|_| ()),
        Err(lost())
    );
    for cache in [None, Some(&cache)] {
        assert_eq!(
            create(device.as_ref(), SOURCE, "one", cache).map(|_| ()),
            Err(lost())
        );
    }
    assert_eq!(data(device.as_ref(), &mut cache), Err(lost()));
}

/// 取り出したデータはその入口のコンパイルを含み、別の device でもコンパイルに落ちない指定で読んで作れる。
#[cfg(feature = "artifact-inspection")]
#[test]
#[ignore = "requires a Metal device; reads an archive; run without MTL_SHADER_VALIDATION"]
fn the_data_holds_the_functions_created_through_the_cache() {
    use fandhe_silicon_core::execution::MslMathMode;

    assert!(
        std::env::var_os("MTL_SHADER_VALIDATION").is_none(),
        "MTL_SHADER_VALIDATION must not be set for this test"
    );
    let _serial = serial();
    let device = new_device();
    let mut cache = new_cache(device.as_ref());
    let mut options = PipelineCreationOptions::new();
    options.cache = Some(&cache);
    device
        .compute()
        .expect("compute")
        .create_pipeline_reported(
            PipelineInput::MslWithOptions {
                source: SOURCE,
                entry_point: "one",
                math_mode: MslMathMode::Safe,
            },
            &BindingLayout::new(vec![0]),
            &options,
        )
        .expect("create");
    let sealed = data(device.as_ref(), &mut cache).expect("data");

    let path = std::env::temp_dir().join(format!(
        "fandhe-silicon-pipeline-cache-test-{}.bin",
        std::process::id()
    ));
    std::fs::write(&path, opened(&sealed)).expect("write");
    let reader = new_device();
    let hooks = reader.artifact_hooks().expect("artifact_hooks");
    let from_archive = |entry_point: &str| {
        hooks
            .create_pipeline_from_archive_path(SOURCE, entry_point, MslMathMode::Safe, &path, true)
            .is_ok()
    };
    let results = (from_archive("one"), from_archive("two"));
    std::fs::remove_file(&path).expect("remove");
    assert_eq!(results, (true, false));
}
