//! 試験用の device で、確保 → upload → 空の記録先の submit → poll → `download_async` の順に流し、
//! 戻りを CPU の参照とバイトで比べる単体試験（TASK-642 のポインタ）。
//! compute は走らないので参照は入力の写し。device に触らず、どの OS でも流れる。

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::stub_device::StubDeviceProvider;

type Downloaded = Vec<Result<Vec<u8>, ContractError>>;

fn stub_device() -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
    .expect("device")
}

/// compute を走らせないので、参照は入力の写し。
fn cpu_reference(input: &[u8]) -> Vec<u8> {
    input.to_vec()
}

/// 入力を device に通して読み戻す。`poll` の完了と callback が 1 回だけ呼ばれることも確かめる。
fn run_flow(device: &dyn Device, input: &[u8]) -> Vec<u8> {
    let len = u64::try_from(input.len()).expect("len");
    let m = device.memory();
    let q = device.queue();
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let h = m.allocate(len, usage).expect("allocate");
    m.upload(&h, 0, input).expect("upload");

    let token = q.submit(q.create_encoder(), &[]).expect("submit");
    assert_eq!(q.poll(token), CompletionState::Complete);

    let slot: Arc<Mutex<Downloaded>> = Arc::default();
    let sink = Arc::clone(&slot);
    m.download_async(
        &h,
        0,
        len,
        Box::new(move |r| sink.lock().expect("lock").push(r)),
    );
    let mut got = slot.lock().expect("lock");
    assert_eq!(got.len(), 1);
    let out = got.remove(0).expect("download");
    drop(got);
    m.free(h);
    out
}

fn u32_bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

const U32_INPUT: [u32; 16] = [
    0,
    1,
    u32::MAX,
    0x8000_0000,
    0x7FFF_FFFF,
    0x0101_0101,
    0x0202_0202,
    0x0303_0303,
    0x0404_0404,
    0x0505_0505,
    0x0606_0606,
    0x0707_0707,
    0x0808_0808,
    0x0909_0909,
    0x0A0A_0A0A,
    0x0B0B_0B0B,
];

/// f32 のビット列。`-0.0`・NaN の別のビット・無限大・非正規化数を含む。
const F32_BITS: [u32; 16] = [
    0x0000_0000,
    0x8000_0000,
    0x7FC0_0000,
    0x7FC0_0001,
    0xFFC0_0000,
    0x7F80_0000,
    0xFF80_0000,
    0x0000_0001,
    0x7F7F_FFFF,
    0x0080_0000,
    0x3F80_0000,
    0xBF80_0000,
    0x4049_0FDB,
    0x3DCC_CCCD,
    0xC2F6_E979,
    0x5F00_0000,
];

// TASK-642 のポインタ（CMD-36）
#[test]
fn stub_flow_u32_boundary_bits_match_cpu_reference() {
    let device = stub_device();
    let input = u32_bytes(&U32_INPUT);
    assert_eq!(input.len(), 64);
    let out = run_flow(device.as_ref(), &input);
    assert_eq!(out, cpu_reference(&input));
}

// TASK-642 のポインタ（CMD-36）
#[test]
fn stub_flow_f32_special_bits_match_cpu_reference() {
    let device = stub_device();
    let input = u32_bytes(&F32_BITS);
    let out = run_flow(device.as_ref(), &input);
    assert_eq!(out, cpu_reference(&input));
}

// TASK-642 のポインタ（CMD-36）
#[test]
fn stub_flow_empty_input_matches_cpu_reference() {
    let device = stub_device();
    let out = run_flow(device.as_ref(), &[]);
    assert!(out.is_empty());
    assert_eq!(out, cpu_reference(&[]));
}
