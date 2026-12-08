//! f32 の小さな確かめ（core の `run_f32_probe`）を Metal の device で 2 操作 × 2 経路に呼ぶ試験（TASK-1347 のポインタ）。
//!
//! 単体試験のビルドの中にだけ置く。判定の値は固定せず、`Ok`・出力の長さ・出力のビット列の標準出力への書き出しだけを確かめる。
//! 純粋な部品とその試験はどの OS でも流れる。device の要る試験は macOS の `device` module にあり、すべて `#[ignore]` 付き。

use fandhe_silicon_core::native_kernel::{NativeKernelOp, NativeKernelRequest, NativeKernelRoute};

/// 入力の要素数。
const PROBE_LEN: u64 = 768;
/// `AtomicAdd` の出力の要素数。
const ATOMIC_OUTPUTS: u64 = 3;
/// どの操作でも読み戻す出力の要素数。
const PROBE_OUTPUTS: usize = 3;

const OPS: [NativeKernelOp; 2] = [NativeKernelOp::SubgroupSumF32, NativeKernelOp::AtomicAdd];
const ROUTES: [NativeKernelRoute; 2] = [NativeKernelRoute::Native, NativeKernelRoute::GpuEmulated];

/// ビット列が `(i % 256) + 1` の正の非正規化数を `PROBE_LEN` 要素並べた入力。
fn probe_input() -> Vec<f32> {
    (0..PROBE_LEN as u32)
        .map(|i| f32::from_bits((i % 256) + 1))
        .collect()
}

/// 操作と経路から要求を作る。`m` は `AtomicAdd` のときだけ `Some`。
fn probe_request(op: NativeKernelOp, route: NativeKernelRoute) -> NativeKernelRequest {
    NativeKernelRequest {
        op,
        route,
        n: PROBE_LEN,
        m: (op == NativeKernelOp::AtomicAdd).then_some(ATOMIC_OUTPUTS),
    }
}

fn route_letter(route: NativeKernelRoute) -> &'static str {
    if route == NativeKernelRoute::Native {
        "N"
    } else {
        "G"
    }
}

/// 出力のビット列を 8 桁の 16 進で並べた 1 行。
fn probe_line(op: NativeKernelOp, route: NativeKernelRoute, out: &[f32]) -> String {
    let bits: Vec<String> = out.iter().map(|v| format!("{:08x}", v.to_bits())).collect();
    format!(
        "probe op={} route={} bits={}",
        op.name(),
        route_letter(route),
        bits.join(",")
    )
}

#[cfg(test)]
mod pure_tests {
    use super::*;

    #[test]
    fn probe_input_is_768_positive_subnormals() {
        let input = probe_input();
        assert_eq!(input.len(), 768);
        assert!(
            input
                .iter()
                .all(|v| v.is_subnormal() && v.is_sign_positive())
        );
        assert_eq!(input[0].to_bits(), 1);
        assert_eq!(input[255].to_bits(), 256);
        assert_eq!(input[256].to_bits(), 1);
    }

    #[test]
    fn probe_requests_have_three_outputs() {
        for op in OPS {
            for route in ROUTES {
                let request = probe_request(op, route);
                assert_eq!(request.op, op);
                assert_eq!(request.route, route);
                assert_eq!(request.n, 768);
                let expected_m = (op == NativeKernelOp::AtomicAdd).then_some(3);
                assert_eq!(request.m, expected_m);
                assert_eq!(request.output_len().unwrap(), PROBE_OUTPUTS as u64);
            }
        }
    }

    #[test]
    fn probe_line_has_the_fixed_form() {
        let out = [0.0, f32::from_bits(1), -0.0];
        assert_eq!(
            probe_line(
                NativeKernelOp::AtomicAdd,
                NativeKernelRoute::GpuEmulated,
                &out
            ),
            "probe op=atomic_add route=G bits=00000000,00000001,80000000"
        );
        assert_eq!(route_letter(NativeKernelRoute::Native), "N");
        assert_eq!(route_letter(NativeKernelRoute::GpuEmulated), "G");
    }
}

#[cfg(all(target_os = "macos", feature = "native-blocking-wait"))]
mod device {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    use crate::backend_metal::MetalDeviceProvider;
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::native_kernel::run_f32_probe;

    const LIMIT: Duration = Duration::from_secs(30);

    /// 本体を別のスレッドで流し、上限の時間で打ち切る。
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

    fn open() -> Box<dyn Device> {
        MetalDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .unwrap_or_else(|e| panic!("request failed: {e:?}"))
    }

    /// 1 組を流し、`Ok` と出力の長さを確かめて、ビット列を 1 行書く。
    fn run_probe(op: NativeKernelOp, route: NativeKernelRoute) {
        within(move || {
            let device = open();
            let request = probe_request(op, route);
            let out = run_f32_probe(device.as_ref(), &request, &probe_input())
                .unwrap_or_else(|e| panic!("probe failed for {request:?}: {e:?}"));
            assert_eq!(out.len(), PROBE_OUTPUTS);
            println!("{}", probe_line(op, route, &out));
        });
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn subgroup_sum_f32_native_probe() {
        run_probe(NativeKernelOp::SubgroupSumF32, NativeKernelRoute::Native);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn subgroup_sum_f32_gpu_emulated_probe() {
        run_probe(
            NativeKernelOp::SubgroupSumF32,
            NativeKernelRoute::GpuEmulated,
        );
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn atomic_add_native_probe() {
        run_probe(NativeKernelOp::AtomicAdd, NativeKernelRoute::Native);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn atomic_add_gpu_emulated_probe() {
        run_probe(NativeKernelOp::AtomicAdd, NativeKernelRoute::GpuEmulated);
    }
}
