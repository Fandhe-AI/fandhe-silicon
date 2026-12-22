//! f32 の小さな確かめの試験のうち、背後実装によらない純粋な部品とその単体試験（TASK-1347・TASK-1349 のポインタ）。
//!
//! Metal の試験（`metal_native_probe_device_tests`）と CUDA の試験（`cuda_native_probe_device_tests`）が共有する。
//! 2 操作 × 2 経路の組・入力・要求の組み立て・出力のビット列の 1 行の書式を持ち、device には触れない。

use fandhe_silicon_core::native_kernel::{NativeKernelOp, NativeKernelRequest, NativeKernelRoute};

/// 入力の要素数。
const PROBE_LEN: u64 = 768;
/// `AtomicAdd` の出力の要素数。
const ATOMIC_OUTPUTS: u64 = 3;
/// どの操作でも読み戻す出力の要素数。
pub(crate) const PROBE_OUTPUTS: usize = 3;

const OPS: [NativeKernelOp; 2] = [NativeKernelOp::SubgroupSumF32, NativeKernelOp::AtomicAdd];
const ROUTES: [NativeKernelRoute; 2] = [NativeKernelRoute::Native, NativeKernelRoute::GpuEmulated];

/// ビット列が `(i % 256) + 1` の正の非正規化数を `PROBE_LEN` 要素並べた入力。
pub(crate) fn probe_input() -> Vec<f32> {
    (0..PROBE_LEN as u32)
        .map(|i| f32::from_bits((i % 256) + 1))
        .collect()
}

/// 操作と経路から要求を作る。`m` は `AtomicAdd` のときだけ `Some`。
pub(crate) fn probe_request(op: NativeKernelOp, route: NativeKernelRoute) -> NativeKernelRequest {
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
pub(crate) fn probe_line(op: NativeKernelOp, route: NativeKernelRoute, out: &[f32]) -> String {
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
