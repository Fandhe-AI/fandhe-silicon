//! 2 つの workgroup が flag と値で通信するカーネルを Metal の device で流す観測の試験（TASK-2047 のポインタ）。
//!
//! 単体試験のビルドの中にだけ置く。値は assert せず、固定の 1 行を標準エラーへ書き出す。上限の時間を過ぎたら失敗とする。
//! 純粋な部品とその試験はどの OS でも流れる。device の要る試験は macOS の `device` module にあり、すべて `#[ignore]` 付き。

use fandhe_silicon_core::error::ContractError;

/// 送り側が書く値。
const SENT_VALUE: u32 = 42;
/// 受け側が flag を読む回数の上限。
const SPIN_LIMIT: u32 = 1_000_000;
/// 投入する threadgroup の数（0 が送り側、1 が受け側）。
const GROUPS: [u32; 3] = [2, 1, 1];
/// 1 つの threadgroup のスレッド数。
const THREADS: [u32; 3] = [1, 1, 1];

/// fence で順序を付ける 1 本目の entry 名。
const FLAG_FENCE_ENTRY: &str = "flag_fence";
/// barrier と fetch で順序を付ける 2 本目の entry 名。
const BARRIER_FETCH_ENTRY: &str = "barrier_fetch";

/// 1 本目。atomic の読み書きは relaxed だけで、順序は fence で付ける。束縛は値・flag・出力（`[見たか, 値]`）の順。
const FLAG_FENCE_MSL: &str = r#"#include <metal_stdlib>
using namespace metal;
kernel void flag_fence(
    device atomic_uint* value [[buffer(0)]],
    device atomic_uint* flag [[buffer(1)]],
    device uint* out [[buffer(2)]],
    uint gid [[threadgroup_position_in_grid]])
{
    if (gid == 0u) {
        atomic_store_explicit(value, 42u, memory_order_relaxed);
        atomic_thread_fence(mem_flags::mem_device, memory_order_release, thread_scope_device);
        atomic_store_explicit(flag, 1u, memory_order_relaxed);
    } else {
        uint seen = 0u;
        for (uint i = 0u; i < 1000000u; ++i) {
            uint f = atomic_load_explicit(flag, memory_order_relaxed);
            if (f != 0u) {
                seen = 1u;
                break;
            }
        }
        uint v = 0u;
        if (seen != 0u) {
            atomic_thread_fence(mem_flags::mem_device, memory_order_acquire, thread_scope_device);
            v = atomic_load_explicit(value, memory_order_relaxed);
        }
        out[0] = seen;
        out[1] = v;
    }
}
"#;

/// 2 本目。順序は threadgroup_barrier で付け、flag は fetch_add で立てる。各 threadgroup は 1 スレッドなので barrier には全スレッドが届く。
const BARRIER_FETCH_MSL: &str = r#"#include <metal_stdlib>
using namespace metal;
kernel void barrier_fetch(
    device atomic_uint* value [[buffer(0)]],
    device atomic_uint* flag [[buffer(1)]],
    device uint* out [[buffer(2)]],
    uint gid [[threadgroup_position_in_grid]])
{
    if (gid == 0u) {
        atomic_store_explicit(value, 42u, memory_order_relaxed);
        threadgroup_barrier(mem_flags::mem_device, memory_order_release, thread_scope_device);
        atomic_fetch_add_explicit(flag, 1u, memory_order_relaxed);
    } else {
        uint seen = 0u;
        for (uint i = 0u; i < 1000000u; ++i) {
            uint f = atomic_load_explicit(flag, memory_order_relaxed);
            if (f != 0u) {
                seen = 1u;
                break;
            }
        }
        threadgroup_barrier(mem_flags::mem_device, memory_order_acquire, thread_scope_device);
        uint v = atomic_load_explicit(value, memory_order_relaxed);
        out[0] = seen;
        out[1] = v;
    }
}
"#;

/// 1 本目の観測の行の先頭。
const FLAG_FENCE_PREFIX: &str = "sync-combination-observe:";
/// 2 本目の観測の行の先頭。
const BARRIER_FETCH_PREFIX: &str = "sync-combination-observe-barrier:";

/// `ContractError` の variant 名。`Debug` の先頭の識別子を取る。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn error_variant(e: &ContractError) -> String {
    format!("{e:?}")
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect()
}

/// 出力の 2 語を「flag を見たか」「読んだ値」にする。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn decode_output(words: &[u32]) -> (bool, u32) {
    (words[0] != 0, words[1])
}

/// 観測の固定の 1 行。`create` は作成の結果（`Err` は variant 名）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn observe_line(prefix: &str, create: Result<(), &str>, flag_seen: bool, value: u32) -> String {
    let create = match create {
        Ok(()) => "Ok".to_string(),
        Err(variant) => format!("Err:{variant}"),
    };
    format!("{prefix} create={create} flag_seen={flag_seen} value={value}")
}

#[cfg(test)]
mod pure_tests {
    use super::*;

    #[test]
    fn observe_line_has_the_fixed_form() {
        assert_eq!(
            observe_line(FLAG_FENCE_PREFIX, Ok(()), true, 42),
            "sync-combination-observe: create=Ok flag_seen=true value=42"
        );
        assert_eq!(
            observe_line(BARRIER_FETCH_PREFIX, Err("Timeout"), false, 0),
            "sync-combination-observe-barrier: create=Err:Timeout flag_seen=false value=0"
        );
        assert_eq!(error_variant(&ContractError::Timeout), "Timeout");
        assert_eq!(
            error_variant(&ContractError::InvalidArgument("x y".to_string())),
            "InvalidArgument"
        );
    }

    #[test]
    fn decode_output_reads_seen_and_value() {
        assert_eq!(decode_output(&[0, 0]), (false, 0));
        assert_eq!(decode_output(&[1, 42]), (true, 42));
    }

    #[test]
    fn the_two_kernels_define_one_entry_and_use_the_named_functions() {
        for (source, entry) in [
            (FLAG_FENCE_MSL, FLAG_FENCE_ENTRY),
            (BARRIER_FETCH_MSL, BARRIER_FETCH_ENTRY),
        ] {
            assert_eq!(source.matches("kernel void ").count(), 1);
            assert!(source.contains(&format!("kernel void {entry}(")));
            assert!(source.contains(&format!("{SENT_VALUE}u")));
            assert!(source.contains(&format!("{SPIN_LIMIT}u")));
            assert!(source.contains("mem_flags::mem_device"));
            assert!(source.contains("thread_scope_device"));
            assert!(source.contains("memory_order_release"));
            assert!(source.contains("memory_order_acquire"));
            // atomic の読み書きの呼び出しは relaxed だけ。
            for line in source.lines().filter(|l| l.contains("_explicit(")) {
                assert!(line.contains("memory_order_relaxed"), "{line}");
                assert!(!line.contains("memory_order_acquire"), "{line}");
                assert!(!line.contains("memory_order_release"), "{line}");
            }
        }
        assert_eq!(FLAG_FENCE_MSL.matches("atomic_thread_fence(").count(), 2);
        assert!(!FLAG_FENCE_MSL.contains("atomic_fetch_"));
        assert!(!FLAG_FENCE_MSL.contains("threadgroup_barrier("));
        assert_eq!(BARRIER_FETCH_MSL.matches("threadgroup_barrier(").count(), 2);
        assert!(BARRIER_FETCH_MSL.contains("atomic_fetch_add_explicit"));
        assert!(!BARRIER_FETCH_MSL.contains("atomic_thread_fence("));
        assert_eq!(GROUPS, [2, 1, 1]);
        assert_eq!(THREADS, [1, 1, 1]);
    }
}

#[cfg(all(target_os = "macos", feature = "native-blocking-wait"))]
mod device {
    use std::sync::mpsc;
    use std::time::Duration;

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::error::CompletionState;
    use fandhe_silicon_core::execution::{Binding, BindingLayout, PipelineInput};
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

    use super::{
        BARRIER_FETCH_ENTRY, BARRIER_FETCH_MSL, BARRIER_FETCH_PREFIX, FLAG_FENCE_ENTRY,
        FLAG_FENCE_MSL, FLAG_FENCE_PREFIX, GROUPS, THREADS, decode_output, error_variant,
        observe_line,
    };
    use crate::backend_metal::MetalDeviceProvider;

    /// 試験 1 本の上限。
    const LIMIT: Duration = Duration::from_secs(30);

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
                panic!("the test body did not end within {LIMIT:?}")
            }
        }
    }

    /// `ComputeOnly` の device を作る。
    fn open() -> Box<dyn Device> {
        match MetalDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        }) {
            Ok(d) => d,
            Err(e) => panic!("request failed: {e:?}"),
        }
    }

    /// 0 で埋めた `len` バイトのバッファを作る。
    fn zeroed(device: &dyn Device, len: u64) -> BufferHandle {
        let memory = device.memory();
        let handle = memory
            .allocate(
                len,
                BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
            )
            .expect("allocate");
        let zeros = vec![0u8; usize::try_from(len).expect("len")];
        memory.upload(&handle, 0, &zeros).expect("upload");
        handle
    }

    /// 1 本のカーネルを流し、観測の 1 行を標準エラーへ書く。作成の失敗は行に出して通し、それより後の失敗は試験の失敗にする。
    fn run_observation(prefix: &str, source: &str, entry: &str) {
        let device = open();
        let compute = device.compute().expect("compute ops");
        let pipeline = match compute.create_pipeline(
            PipelineInput::Msl {
                source,
                entry_point: entry,
            },
            &BindingLayout::new(vec![0, 1, 2]),
        ) {
            Ok(p) => p,
            Err(e) => {
                eprintln!(
                    "{}",
                    observe_line(prefix, Err(&error_variant(&e)), false, 0)
                );
                return;
            }
        };
        let value = zeroed(device.as_ref(), 4);
        let flag = zeroed(device.as_ref(), 4);
        let out = zeroed(device.as_ref(), 8);

        let queue = device.queue();
        let mut encoder = queue.create_encoder();
        queue
            .dispatch_ex(
                &mut encoder,
                &pipeline,
                &[
                    Binding::new(0, &value, 0),
                    Binding::new(1, &flag, 0),
                    Binding::new(2, &out, 0),
                ],
                &[],
                GROUPS,
                THREADS,
                &[],
            )
            .expect("dispatch_ex");
        let token = queue.submit(encoder, &[]).expect("submit");
        queue.wait_blocking(token, Some(LIMIT)).expect("wait");
        assert_eq!(queue.poll(token), CompletionState::Complete);

        let bytes = device
            .memory()
            .download_blocking(&out, 0, 8)
            .expect("download");
        let (words, rest) = bytes.as_chunks::<4>();
        assert!(rest.is_empty());
        let words: Vec<u32> = words.iter().map(|w| u32::from_ne_bytes(*w)).collect();
        assert_eq!(words.len(), 2);
        let (seen, observed) = decode_output(&words);

        for buffer in [value, flag, out] {
            device.memory().free(buffer);
        }
        eprintln!("{}", observe_line(prefix, Ok(()), seen, observed));
    }

    // 項目 ID のポインタ: COMP-115
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn observe_two_workgroups_flag_and_value() {
        within(|| run_observation(FLAG_FENCE_PREFIX, FLAG_FENCE_MSL, FLAG_FENCE_ENTRY));
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn observe_two_workgroups_with_barrier_and_fetch() {
        within(|| run_observation(BARRIER_FETCH_PREFIX, BARRIER_FETCH_MSL, BARRIER_FETCH_ENTRY));
    }
}
