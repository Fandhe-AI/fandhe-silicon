//! f32 の小さな確かめ（core の `run_f32_probe`）を Metal の device で 2 操作 × 2 経路に呼ぶ試験（TASK-1347 のポインタ）。
//!
//! 単体試験のビルドの中にだけ置く。判定の値は固定せず、`Ok`・出力の長さ・出力のビット列の標準出力への書き出しだけを確かめる。
//! 純粋な部品とその単体試験は `native_probe_test_shared`（CUDA の試験と共有）。device の要る試験は macOS の `device` module にあり、すべて `#[ignore]` 付き。

#[cfg(all(target_os = "macos", feature = "native-blocking-wait"))]
mod device {
    use std::sync::mpsc;
    use std::time::Duration;

    use crate::backend_metal::MetalDeviceProvider;
    use crate::native_probe_test_shared::{PROBE_OUTPUTS, probe_input, probe_line, probe_request};
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::native_kernel::{NativeKernelOp, NativeKernelRoute, run_f32_probe};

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
