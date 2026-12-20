//! CUDA の device の上で、`CudaCWithOptions` の定義の違いが PTX のテキストとキャッシュキーに反映されることを確かめる試験（TASK-1679 のポインタ）。
//! device の要る試験は ignore 属性付き。失敗の文言は固定の英語で、PTX・値・ログを含めない。
//! 4/6 の試験の module の定数を使うので、その module と同じ feature の組のときだけ存在する。
#![cfg(all(feature = "native-blocking-wait", feature = "test-support"))]

use super::*;
use crate::cuda_cudac_defines_device_tests::{ENTRY, SET_A, SET_B, SOURCE};
use std::sync::mpsc;
use std::time::Duration;

/// device の部分の上限。
const LIMIT: Duration = Duration::from_secs(60);

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
fn within(body: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        body();
        let _ = sender.send(());
    });
    match receiver.recv_timeout(LIMIT) {
        Ok(()) => {
            let _ = handle.join();
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            if let Err(payload) = handle.join() {
                std::panic::resume_unwind(payload);
            }
            panic!("the test body ended without reporting");
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("the test body did not end within the limit")
        }
    }
}

fn device() -> CudaDevice {
    open_device(DeviceRequest {
        backend: BACKEND,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .unwrap_or_else(|_| panic!("CUDA device"))
}

/// 定義の列から NVRTC の引数を組み、`SOURCE` を PTX のテキストにする。
fn ptx(d: &CudaDevice, defines: &[CudaDefine<'_>]) -> String {
    let list = nvrtc_options(
        d.compute_capability,
        &CudaCOptions::new().with_defines(defines),
    )
    .unwrap_or_else(|_| panic!("nvrtc options"));
    compile_cuda_c_with_options(SOURCE, list)
        .unwrap_or_else(|_| panic!("NVRTC"))
        .to_src()
}

fn key(d: &CudaDevice, options: CudaCOptions<'_>) -> Option<CacheKey> {
    let input = PipelineInput::CudaCWithOptions {
        source: SOURCE,
        entry_point: ENTRY,
        options,
    };
    d.pipeline_cache_key(&input, false)
}

// ART-135
/// 定義の組 A と B で PTX のテキストが異なり、組 A を 2 回作ると等しい。
#[test]
#[ignore = "requires a CUDA device"]
fn different_defines_give_different_ptx() {
    within(|| {
        let d = device();
        let a = SET_A.defines();
        let b = SET_B.defines();
        let ptx_a = ptx(&d, &a);
        let ptx_b = ptx(&d, &b);
        let ptx_a2 = ptx(&d, &a);
        assert!(ptx_a != ptx_b, "PTX must differ between define sets");
        assert!(ptx_a == ptx_a2, "PTX must be stable for the same defines");
    });
}

// ART-135
/// device の上で、組 A と B のキーは `options_hash` と `specialization_hash` が異なり、ほかの欄は等しい。
#[test]
#[ignore = "requires a CUDA device"]
fn different_defines_give_different_keys_on_the_device() {
    within(|| {
        let d = device();
        let a = SET_A.defines();
        let b = SET_B.defines();
        let ka = key(&d, CudaCOptions::new().with_defines(&a)).expect("key A");
        let kb = key(&d, CudaCOptions::new().with_defines(&b)).expect("key B");
        let ka2 = key(&d, CudaCOptions::new().with_defines(&a)).expect("key A again");
        assert!(
            ka.options_hash != kb.options_hash,
            "options_hash must differ"
        );
        assert!(
            ka.specialization_hash != kb.specialization_hash,
            "specialization_hash must differ"
        );
        assert!(ka.source_hash == kb.source_hash, "source_hash must match");
        assert!(ka.compiler_id == kb.compiler_id, "compiler_id must match");
        assert!(
            ka.compiler_version == kb.compiler_version,
            "compiler_version must match"
        );
        assert!(ka.target == kb.target, "target must match");
        assert!(
            ka.driver_version == kb.driver_version,
            "driver_version must match"
        );
        assert!(ka == ka2, "the same defines must give the same key");
    });
}

// ART-135
/// 定義に include の置き場所が加わると、device の上でもキーは返らない。
#[test]
#[ignore = "requires a CUDA device"]
fn defines_with_include_paths_return_no_key_on_the_device() {
    within(|| {
        let d = device();
        let a = SET_A.defines();
        let paths = ["include"];
        let options = CudaCOptions::new()
            .with_defines(&a)
            .with_include_paths(&paths);
        assert!(key(&d, options).is_none(), "no key expected");
    });
}
