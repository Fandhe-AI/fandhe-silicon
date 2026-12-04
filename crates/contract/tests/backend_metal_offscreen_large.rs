//! Metal の背後実装が、入力の検査を通る最大の描画先 1 枚（16384×16384 の `Rgba32Float`、4 GiB）の作成に返す値の確認（TASK-382 のポインタ）。
//!
//! 作れた場合と、Metal が作れなかった場合のどちらも受け、どちらだったかを 1 行で出す。作れなかった場合の値は、ちょうど 4 GiB の
//! `AllocationFailed` だけを受ける。描画先は 1 枚だけ作り、描かず、作れたらすぐ破棄する。作れるまで・作れなくなるまで繰り返さない。
//! 4 GiB を確保するので、ほかの device の試験とは別のファイルに置き、専用の実機の回で単独で流す。
//! macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{DeviceOwnership, DeviceProvider, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::PixelFormat;

const SIZE: u32 = 16384;
const REQUESTED_BYTES: u64 = 4_294_967_296;

#[test]
#[ignore = "touches the Metal device and allocates 4 GiB; run alone in a dedicated device session"]
fn one_target_of_four_gib_is_created_or_reports_its_exact_bytes() {
    let device = match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::Graphics,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(device) => device,
        Err(e) => panic!("request must succeed: {e:?}"),
    };
    assert_eq!(device.limits().max_texture_size, SIZE);
    let graphics = device.graphics().expect("graphics ops");
    let outcome = match graphics.create_offscreen_target(SIZE, SIZE, PixelFormat::Rgba32Float) {
        Ok(target) => {
            graphics.destroy_offscreen_target(target);
            "created"
        }
        Err(ContractError::AllocationFailed {
            requested_bytes: REQUESTED_BYTES,
        }) => "failed",
        Err(e) => panic!("unexpected error: {e:?}"),
    };
    println!(
        "offscreen_large: {outcome} {SIZE}x{SIZE} Rgba32Float requested_bytes={REQUESTED_BYTES}"
    );
}
