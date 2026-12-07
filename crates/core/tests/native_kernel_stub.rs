//! N・G のカーネルを走らせる口の型と、試験用の device の答えを固定する公開テスト（TASK-933）。
#![cfg(all(feature = "test-support", feature = "native-blocking-wait"))]

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::native_kernel::{
    MARKER_BYTES, NativeKernelOp, NativeKernelRequest, NativeKernelRoute,
};
use fandhe_silicon_core::stub_device::StubDevice;

const OPS: [NativeKernelOp; 4] = [
    NativeKernelOp::F16Fma,
    NativeKernelOp::SubgroupSumU32,
    NativeKernelOp::SubgroupSumF32,
    NativeKernelOp::AtomicAdd,
];

fn device(profile: Profile) -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend: BackendKind::Metal,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    })
}

fn buf(d: &StubDevice, bytes: u64) -> BufferHandle {
    d.memory()
        .allocate(bytes, BufferUsage::STORAGE)
        .expect("alloc")
}

fn req(op: NativeKernelOp, route: NativeKernelRoute, n: u64) -> NativeKernelRequest {
    let m = (op == NativeKernelOp::AtomicAdd).then_some(4);
    NativeKernelRequest { op, route, n, m }
}

struct Set {
    inputs: Vec<BufferHandle>,
    output: BufferHandle,
    marker: BufferHandle,
}

fn set(d: &StubDevice, r: &NativeKernelRequest) -> Set {
    let elem = if r.op == NativeKernelOp::F16Fma { 2 } else { 4 };
    let in_bytes = r.n * elem;
    let out_bytes = r.output_len().expect("len") * elem;
    Set {
        inputs: (0..r.op.input_count()).map(|_| buf(d, in_bytes)).collect(),
        output: buf(d, out_bytes),
        marker: buf(d, MARKER_BYTES),
    }
}

fn run(d: &StubDevice, r: &NativeKernelRequest, s: &Set) -> Result<(), ContractError> {
    let ins: Vec<&BufferHandle> = s.inputs.iter().collect();
    d.native_kernels()
        .expect("port")
        .run(r, &ins, &s.output, &s.marker)
}

fn is_invalid(r: Result<(), ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(_)))
}

#[test]
fn port_depends_on_profile() {
    assert!(device(Profile::CpuOnly).native_kernels().is_none());
    assert!(device(Profile::ComputeOnly).native_kernels().is_some());
    assert!(device(Profile::Graphics).native_kernels().is_some());
}

#[test]
fn enum_values() {
    assert_eq!(NativeKernelRoute::Native.marker(), 0x4E);
    assert_eq!(NativeKernelRoute::GpuEmulated.marker(), 0x47);
    let names: Vec<_> = OPS.iter().map(|o| o.name()).collect();
    assert_eq!(
        names,
        [
            "f16_fma",
            "subgroup_sum_u32",
            "subgroup_sum_f32",
            "atomic_add"
        ]
    );
    let counts: Vec<_> = OPS.iter().map(|o| o.input_count()).collect();
    assert_eq!(counts, [3, 1, 1, 1]);
    let keys: Vec<_> = OPS.iter().map(|o| o.feature()).collect();
    assert_eq!(keys[1], keys[2]);
    assert_ne!(keys[0], keys[1]);
    assert_ne!(keys[1], keys[3]);
    // 外の crate の match には `_` の腕が要る。
    let tag = |r: NativeKernelRoute| match r {
        NativeKernelRoute::Native => 1,
        NativeKernelRoute::GpuEmulated => 2,
        _ => 0,
    };
    assert_eq!(tag(NativeKernelRoute::Native), 1);
    assert_eq!(tag(NativeKernelRoute::GpuEmulated), 2);
}

#[test]
fn output_len_boundaries() {
    let g = NativeKernelRoute::GpuEmulated;
    let sub = |n| req(NativeKernelOp::SubgroupSumU32, g, n);
    for (n, want) in [(1, 1), (255, 1), (256, 1), (257, 2), (65_539, 257)] {
        assert_eq!(sub(n).output_len().unwrap(), want);
    }
    for m in [1, 64, 4096] {
        let r = NativeKernelRequest {
            op: NativeKernelOp::AtomicAdd,
            route: g,
            n: 10,
            m: Some(m),
        };
        assert_eq!(r.output_len().unwrap(), m);
    }
    let f = req(NativeKernelOp::F16Fma, g, 77);
    assert_eq!(f.output_len().unwrap(), 77);
}

#[test]
fn invalid_values_are_rejected() {
    let d = device(Profile::ComputeOnly);
    let g = NativeKernelRoute::GpuEmulated;
    // m の有無
    let mut r = req(NativeKernelOp::AtomicAdd, g, 8);
    let s = set(&d, &r);
    r.m = None;
    assert!(is_invalid(run(&d, &r, &s)));
    let mut r = req(NativeKernelOp::SubgroupSumF32, g, 8);
    let s = set(&d, &r);
    r.m = Some(1);
    assert!(is_invalid(run(&d, &r, &s)));
    // n == 0 と m == 0
    let r = req(NativeKernelOp::F16Fma, g, 0);
    let s = Set {
        inputs: vec![buf(&d, 2), buf(&d, 2), buf(&d, 2)],
        output: buf(&d, 2),
        marker: buf(&d, 4),
    };
    assert!(is_invalid(run(&d, &r, &s)));
    let mut r = req(NativeKernelOp::AtomicAdd, g, 8);
    let s = set(&d, &r);
    r.m = Some(0);
    assert!(is_invalid(run(&d, &r, &s)));
    // あふれ
    let r = req(NativeKernelOp::SubgroupSumU32, g, u64::MAX);
    let s = set(&d, &req(NativeKernelOp::SubgroupSumU32, g, 8));
    assert!(is_invalid(run(&d, &r, &s)));
    // 上限超え（上限は 2^28 バイト）
    let r = req(NativeKernelOp::SubgroupSumU32, g, (1 << 26) + 1);
    assert!(is_invalid(run(&d, &r, &s)));
    // 入力の本数
    for (op, counts) in [
        (NativeKernelOp::F16Fma, [2usize, 4]),
        (NativeKernelOp::SubgroupSumU32, [0, 2]),
        (NativeKernelOp::AtomicAdd, [0, 2]),
    ] {
        let r = req(op, g, 8);
        let s = set(&d, &r);
        for c in counts {
            let ins: Vec<&BufferHandle> = (0..c).map(|_| &s.inputs[0]).collect();
            let got = d
                .native_kernels()
                .unwrap()
                .run(&r, &ins, &s.output, &s.marker);
            assert!(is_invalid(got), "{op:?} {c}");
        }
    }
    // 大きさの不足
    let r = req(NativeKernelOp::SubgroupSumU32, g, 8);
    let s = Set {
        inputs: vec![buf(&d, 31)],
        output: buf(&d, 4),
        marker: buf(&d, 4),
    };
    assert!(is_invalid(run(&d, &r, &s)));
    let s = Set {
        inputs: vec![buf(&d, 32)],
        output: buf(&d, 4),
        marker: buf(&d, 3),
    };
    assert!(is_invalid(run(&d, &r, &s)));
    let r = req(NativeKernelOp::SubgroupSumU32, g, 257);
    let s = Set {
        inputs: vec![buf(&d, 257 * 4)],
        output: buf(&d, 7),
        marker: buf(&d, 4),
    };
    assert!(is_invalid(run(&d, &r, &s)));
    let s = Set {
        inputs: vec![buf(&d, 257 * 4)],
        output: buf(&d, 8),
        marker: buf(&d, 4),
    };
    assert!(run(&d, &r, &s).is_ok());
    assert_eq!(d.native_kernel_requests().len(), 1);
}

#[test]
fn check_order_and_records() {
    let d = device(Profile::ComputeOnly);
    let other = device(Profile::ComputeOnly);
    let good = req(NativeKernelOp::F16Fma, NativeKernelRoute::Native, 8);
    let bad = req(NativeKernelOp::F16Fma, NativeKernelRoute::Native, 0);
    let own = set(&d, &good);
    let foreign = set(&other, &good);
    let port = d.native_kernels().unwrap();

    // 値の不正が別 device より先
    assert!(is_invalid(run(&d, &bad, &foreign)));
    // 別 device のバッファは入力・出力・印のどれでも拒む
    let f_ins: Vec<&BufferHandle> = foreign.inputs.iter().collect();
    let o_ins: Vec<&BufferHandle> = own.inputs.iter().collect();
    assert!(matches!(
        port.run(&good, &f_ins, &own.output, &own.marker),
        Err(ContractError::DeviceMismatch)
    ));
    assert!(matches!(
        port.run(&good, &o_ins, &foreign.output, &own.marker),
        Err(ContractError::DeviceMismatch)
    ));
    assert!(matches!(
        port.run(&good, &o_ins, &own.output, &foreign.marker),
        Err(ContractError::DeviceMismatch)
    ));
    // 自分のバッファの Native は非対応
    for op in OPS {
        let r = req(op, NativeKernelRoute::Native, 8);
        let s = set(&d, &r);
        match run(&d, &r, &s) {
            Err(ContractError::Unsupported { op: name, .. }) => assert_eq!(name, op.name()),
            other => panic!("{other:?}"),
        }
    }
    assert!(d.native_kernel_requests().is_empty());

    // GpuEmulated は通り、記録が順に積まれる
    let mut want = Vec::new();
    for op in OPS {
        let r = req(op, NativeKernelRoute::GpuEmulated, 8);
        let s = set(&d, &r);
        run(&d, &r, &s).expect("run");
        want.push(r);
    }
    assert_eq!(d.native_kernel_requests(), want);

    // ロストは値の不正より先
    d.simulate_native_kernels_lost();
    assert!(matches!(
        run(&d, &bad, &own),
        Err(ContractError::DeviceLost { .. })
    ));
    assert_eq!(d.native_kernel_requests().len(), 4);
}
