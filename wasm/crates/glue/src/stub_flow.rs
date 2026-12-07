//! 試験用の device で upload → 空の記録先の submit → poll → `download_async` を通し、
//! 入力の `f32` のビット列をそのまま出力へ書く export（feature `stub-flow` の下だけ。TASK-642 のポインタ）。

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{DeviceOwnership, DeviceProvider, DeviceRequest, Profile};
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::stub_device::StubDeviceProvider;

use crate::{OK, REJECTED};

type Slot = Arc<Mutex<Option<Result<Vec<u8>, ContractError>>>>;

/// `input` を試験用の device に通して読み戻し、同じビット列を `out` に書いて 0 を返す。
///
/// 長さが違う、または device のどの段かが失敗したときは `out` を変えずに 1 を返す。
/// 値は変換せずバイト列のまま通すので、`-0.0`・NaN・非正規化数もそのまま返る。
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn stub_flow_f32(input: &[f32], out: &mut [f32]) -> u32 {
    if input.len() != out.len() {
        return REJECTED;
    }
    let bytes: Vec<u8> = input.iter().flat_map(|v| v.to_le_bytes()).collect();
    match flow(&bytes) {
        Some(back) if back.len() == bytes.len() => {
            let (words, _) = back.as_chunks::<4>();
            for (dst, w) in out.iter_mut().zip(words) {
                *dst = f32::from_le_bytes(*w);
            }
            OK
        }
        _ => REJECTED,
    }
}

/// 確保 → upload → submit → poll → 読み戻しを通す。確保した buffer は成否に関わらず解放する。
fn flow(bytes: &[u8]) -> Option<Vec<u8>> {
    let len = u64::try_from(bytes.len()).ok()?;
    let device = StubDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
    .ok()?;
    let m = device.memory();
    let q = device.queue();
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let h = m.allocate(len, usage).ok()?;
    let result = (|| {
        m.upload(&h, 0, bytes).ok()?;
        let token = q.submit(q.create_encoder(), &[]).ok()?;
        if q.poll(token) != CompletionState::Complete {
            return None;
        }
        let slot: Slot = Arc::default();
        let sink = Arc::clone(&slot);
        m.download_async(
            &h,
            0,
            len,
            Box::new(move |r| {
                if let Ok(mut g) = sink.lock() {
                    *g = Some(r);
                }
            }),
        );
        let taken = slot.lock().ok()?.take()?;
        taken.ok()
    })();
    m.free(h);
    result
}
