//! ビルドが持つ背後実装の集合と、含まれない背後実装の要求の照らし（TASK-139 のポインタ）。
//!
//! 集合は feature と target だけで決まり、実行時の検査はしない。
//! 照らしの関数は device を作る前に呼ぶ純粋な検査で、別の背後実装へは倒さない。

use fandhe_silicon_core::backend_set::BackendSet;
use fandhe_silicon_core::device::DeviceRequest;
use fandhe_silicon_core::error::ContractError;

/// このビルドが持つ背後実装の集合を返す。
///
/// - Metal: feature `backend-metal` かつ macOS
/// - Vulkan: feature `backend-vulkan` かつ wasm32 でない。Apple の target では feature `backend-vulkan-portability` も要る
/// - CUDA: feature `backend-cuda` かつ wasm32 でない
/// - GL: feature `backend-gl` かつ wasm32 でも Windows でもない。Apple の target では数えるが、ライブラリを開かずに、
///   部品の作成が理由を返す
///
/// DX12 の compute は device を渡す provider が無いので数えない。
/// Windows の GL（WGL）は、module はあるが数えない（TASK-2602 のポインタ）。
pub const fn enabled_backends() -> BackendSet {
    let mut set = BackendSet::empty();
    if cfg!(all(feature = "backend-metal", target_os = "macos")) {
        set.insert(BackendSet::METAL);
    }
    if cfg!(all(
        all(
            feature = "backend-vulkan",
            any(
                not(target_vendor = "apple"),
                feature = "backend-vulkan-portability"
            )
        ),
        not(target_arch = "wasm32")
    )) {
        set.insert(BackendSet::VULKAN);
    }
    if cfg!(all(feature = "backend-cuda", not(target_arch = "wasm32"))) {
        set.insert(BackendSet::CUDA);
    }
    if cfg!(all(
        feature = "backend-gl",
        not(target_arch = "wasm32"),
        not(target_os = "windows")
    )) {
        set.insert(BackendSet::GL);
    }
    set
}

// Windows の target では、試験を流さない検査（`cargo check`・clippy）もこの式を評価し、GL を数える形を通さない。
#[cfg(target_os = "windows")]
const _: () = assert!(!enabled_backends().contains(BackendSet::GL));

/// `req.backend` がこのビルドに含まれるか照らす。
///
/// 含まれれば `Ok(())`、含まれなければ要求した値の名前を含む
/// `ContractError::InvalidCombination` を返す。副作用は無い。
///
/// 各背後実装の `request` から呼ぶが、背後実装の module は集合と同じ cfg の条件で
/// コンパイルされるため、今の構成では種類の照らしを通れば常に `Ok` になる。
/// cfg の条件がずれたときの安全網として残している。
pub fn check_backend_in_build(req: &DeviceRequest) -> Result<(), ContractError> {
    if enabled_backends().contains(BackendSet::from_kind(req.backend)) {
        Ok(())
    } else {
        Err(ContractError::InvalidCombination(format!(
            "backend {:?} is not included in this build",
            req.backend
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{DeviceOwnership, Profile};

    fn request(backend: BackendKind) -> DeviceRequest {
        DeviceRequest {
            backend,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        }
    }

    fn assert_rejected_with_name(kind: BackendKind, name: &str) {
        match check_backend_in_build(&request(kind)) {
            Err(ContractError::InvalidCombination(msg)) => assert!(msg.contains(name), "{msg}"),
            other => panic!("expected InvalidCombination, got {other:?}"),
        }
    }

    #[test]
    fn enabled_is_subset_of_all() {
        assert!(BackendSet::all().contains(enabled_backends()));
    }

    #[test]
    fn dx12_compute_is_never_enabled() {
        assert!(!enabled_backends().contains(BackendSet::DX12_COMPUTE));
        assert_rejected_with_name(BackendKind::Dx12Compute, "Dx12Compute");
    }

    #[test]
    fn gl_is_enabled_only_with_the_feature_off_wasm32_and_windows() {
        let counted = cfg!(all(
            feature = "backend-gl",
            not(target_arch = "wasm32"),
            not(target_os = "windows")
        ));
        assert_eq!(enabled_backends().contains(BackendSet::GL), counted);
        if !counted {
            assert_rejected_with_name(BackendKind::Gl, "Gl");
        }
    }

    #[test]
    fn enabled_backends_are_accepted() {
        for one in enabled_backends().iter() {
            let kind = one.to_kind().expect("known single bit");
            assert!(check_backend_in_build(&request(kind)).is_ok());
        }
    }

    #[test]
    fn disabled_backends_are_rejected() {
        let all = [
            (BackendKind::Metal, "Metal"),
            (BackendKind::Vulkan, "Vulkan"),
            (BackendKind::Cuda, "Cuda"),
            (BackendKind::Dx12Compute, "Dx12Compute"),
            (BackendKind::Gl, "Gl"),
        ];
        for (kind, name) in all {
            if !enabled_backends().contains(BackendSet::from_kind(kind)) {
                assert_rejected_with_name(kind, name);
            }
        }
    }

    #[test]
    fn wasm32_has_no_backend() {
        if cfg!(target_arch = "wasm32") {
            assert_eq!(enabled_backends(), BackendSet::empty());
        }
    }
}
