//! 下-2 の `f16_fma` に device の buffer を渡し、経路が `Route::Cpu` のときの出力・下-1 の呼び出しの列・
//! 失敗の受け渡しを確かめる（TASK-260）。feature `native-blocking-wait` のビルドにだけ在る（`Cargo.toml` の `[[test]]`）。
//! 置き場の説明は docs/exec-device-cpu-route.md。

mod common;

use common::memory_probe::{MemCall, MemoryProbe};
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps, validate_copy_alignment};
use fandhe_silicon_core::parity::fallback_inputs::{
    F16FmaInputs, FALLBACK_LENGTHS, generate_f16_fma_r, generate_f16_fma_s,
};
use fandhe_silicon_exec::{Exec, F16FmaOperands, OpId, OptIn, Outcome, Route};

const CPU_ONLY: OptIn = OptIn {
    allow_gpu_emulated: false,
    allow_cpu: true,
};
/// 出力の buffer に先に入れておくバイト。
const SENTINEL: u8 = 0xA5;

fn le(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// `a`・`b`・`c`・`out` の順の 4 つの buffer。入力は読み出し、出力は書き込みの用途だけを足す。
fn buffers(dev: &MemoryProbe, columns: [&[u8]; 4]) -> [BufferHandle; 4] {
    let input = BufferUsage::STORAGE | BufferUsage::DOWNLOAD;
    let output = BufferUsage::STORAGE | BufferUsage::UPLOAD;
    let [a, b, c, out] = columns;
    [
        dev.buffer(input, a),
        dev.buffer(input, b),
        dev.buffer(input, c),
        dev.buffer(output, out),
    ]
}

/// 4 つの入力と出力が `n` 要素の、値が固定の buffer。
fn small(dev: &MemoryProbe, n: usize) -> [BufferHandle; 4] {
    let col = |v: u16| le(&vec![v; n]);
    buffers(
        dev,
        [
            &col(0x3C00),
            &col(0x4000),
            &col(0x3C00),
            &vec![SENTINEL; n * 2],
        ],
    )
}

fn call(
    exec: &Exec<'_>,
    opt_in: Option<OptIn>,
    n: u64,
    bufs: &mut [BufferHandle; 4],
) -> Result<Outcome, ContractError> {
    let [a, b, c, out] = bufs;
    exec.f16_fma(opt_in, n, F16FmaOperands::Device { a, b, c, out })
}

fn contents(dev: &MemoryProbe, bufs: &[BufferHandle; 4]) -> [Vec<u8>; 4] {
    [0, 1, 2, 3].map(|i| dev.contents(&bufs[i]))
}

/// 成功した呼び出しの下-1 の呼び出しの列: 入力を `a`・`b`・`c` の順に 1 回ずつ読み、`out` に 1 回書く。
fn expected_calls(bufs: &[BufferHandle; 4], byte_len: u64) -> Vec<MemCall> {
    let [a, b, c, out] = [0, 1, 2, 3].map(|i| bufs[i].__backend_id());
    let download = |buffer| MemCall::Download {
        buffer,
        offset: 0,
        byte_len,
    };
    vec![
        download(a),
        download(b),
        download(c),
        MemCall::Upload {
            buffer: out,
            offset: 0,
            byte_len,
        },
    ]
}

/// 同じ入力を host の形で計算した出力。
fn host_form(inputs: &F16FmaInputs) -> Vec<u16> {
    let dev = MemoryProbe::new();
    let mut out = vec![0u16; inputs.len()];
    let r = Exec::new(&dev, CPU_ONLY).f16_fma(
        None,
        inputs.len() as u64,
        F16FmaOperands::Host {
            a: &inputs.a,
            b: &inputs.b,
            c: &inputs.c,
            out: &mut out,
        },
    );
    assert!(matches!(r, Ok(Outcome::Ran { .. })), "{r:?}");
    out
}

/// device の形で 1 回呼び、出力・入力の不変・報告・下-1 の呼び出しの列を照らす。
fn check_against_host_form(inputs: &F16FmaInputs, by_override: bool) {
    let n = inputs.len();
    let columns = [le(&inputs.a), le(&inputs.b), le(&inputs.c)];
    let dev = MemoryProbe::new();
    let mut bufs = buffers(
        &dev,
        [
            &columns[0],
            &columns[1],
            &columns[2],
            &vec![SENTINEL; n * 2],
        ],
    );
    let (exec, over) = if by_override {
        (Exec::deny_by_default(&dev), Some(CPU_ONLY))
    } else {
        (Exec::new(&dev, CPU_ONLY), None)
    };
    let (r, calls) = dev.record(|| call(&exec, over, n as u64, &mut bufs));
    let Ok(Outcome::Ran { report }) = r else {
        panic!("n {n}: {r:?}");
    };
    assert_eq!(report.route, Some(Route::Cpu));
    assert_eq!(exec.query_route(OpId::F16Fma, over), Ok(report));
    assert_eq!(calls, expected_calls(&bufs, n as u64 * 2), "n {n}");
    assert_eq!(dev.queue_calls(), 0);
    let [a, b, c, out] = contents(&dev, &bufs);
    assert!([a, b, c] == columns, "n {n}: input changed");
    assert!(out == le(&host_form(inputs)), "n {n}: output differs");
}

#[test]
fn output_matches_the_host_form() {
    // BUILD-60
    let s = even(generate_f16_fma_s().expect("s"));
    check_against_host_form(&s, false);
    check_against_host_form(&s, true);
    for n in FALLBACK_LENGTHS {
        check_against_host_form(&even(generate_f16_fma_r(n).expect("r")), false);
    }
}

/// 要素数が奇数なら、先頭の要素を末尾に足して偶数にする。元の要素は全部残る。
fn even(mut inputs: F16FmaInputs) -> F16FmaInputs {
    if !inputs.len().is_multiple_of(2) {
        for column in [&mut inputs.a, &mut inputs.b, &mut inputs.c] {
            column.push(column[0]);
        }
    }
    inputs
}

/// 要素数が奇数だと `n` × 2 バイトが 4 の倍数でないので、最初の読み出しが断られ、4 つの buffer は変わらない。
/// 試験用の device と CUDA の背後実装がこの長さを断る。
#[test]
fn an_odd_length_is_rejected_by_the_lower_layer() {
    let lengths: Vec<usize> = FALLBACK_LENGTHS
        .into_iter()
        .chain([generate_f16_fma_s().expect("s").len()])
        .filter(|n| !n.is_multiple_of(2))
        .collect();
    assert_eq!(lengths, [1, 31, 33, 255, 257, 65_539, 3375]);
    for n in lengths {
        // 2 つ目は、足りないからではないことを見るため、1 要素ぶん大きい buffer。
        for capacity in [n, n + 1] {
            let dev = MemoryProbe::new();
            let mut bufs = small(&dev, capacity);
            let before = contents(&dev, &bufs);
            let byte_len = n as u64 * 2;
            let misaligned = validate_copy_alignment(0, byte_len).expect_err("misaligned");
            let direct = dev.download_blocking(&bufs[0], 0, byte_len);
            assert_eq!(direct, Err(misaligned.clone()), "{n}");
            for (exec, over) in [
                (Exec::new(&dev, CPU_ONLY), None),
                (Exec::deny_by_default(&dev), Some(CPU_ONLY)),
            ] {
                let (r, calls) = dev.record(|| call(&exec, over, n as u64, &mut bufs));
                assert_eq!(r.err(), Some(misaligned.clone()), "{n}");
                assert_eq!(calls, expected_calls(&bufs, byte_len)[..1], "{n}");
                assert_eq!(contents(&dev, &bufs), before, "{n}");
            }
        }
    }
}

#[test]
fn elements_are_little_endian_and_start_at_the_first_byte() {
    // 1.5 × 2.0 + 0.25 = 3.25、-2.0 × 0.5 + 1.0 = 0.0。n は 2、buffer は 4 要素ぶん。
    let dev = MemoryProbe::new();
    let mut bufs = buffers(
        &dev,
        [
            &[0x00, 0x3E, 0x00, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF],
            &[0x00, 0x40, 0x00, 0x38, 0xFF, 0xFF, 0xFF, 0xFF],
            &[0x00, 0x34, 0x00, 0x3C, 0xFF, 0xFF, 0xFF, 0xFF],
            &[SENTINEL; 8],
        ],
    );
    let exec = Exec::new(&dev, CPU_ONLY);
    let (r, calls) = dev.record(|| call(&exec, None, 2, &mut bufs));
    assert!(matches!(r, Ok(Outcome::Ran { .. })), "{r:?}");
    assert_eq!(calls, expected_calls(&bufs, 4));
    assert_eq!(
        dev.contents(&bufs[3]),
        [
            0x80, 0x42, 0x00, 0x00, SENTINEL, SENTINEL, SENTINEL, SENTINEL
        ]
    );
}

#[test]
fn every_failure_is_returned_as_is_and_leaves_the_output() {
    // 使用中の buffer・別の device・ロスト・確保の失敗・下位の API の失敗に当たる値。差し込みは写しの前に返る。
    let errors = [
        ContractError::InvalidArgument("buffer is in use by a submission".to_string()),
        ContractError::DeviceMismatch,
        ContractError::DeviceLost { generation: 7 },
        ContractError::AllocationFailed { requested_bytes: 8 },
        ContractError::BackendFailure {
            op: "download_blocking",
            backend: BackendKind::Vulkan,
            detail: "injected".to_string(),
        },
    ];
    for error in errors {
        for k in 0..4 {
            let dev = MemoryProbe::new();
            let mut bufs = small(&dev, 4);
            let before = contents(&dev, &bufs);
            dev.fail_at(k, error.clone());
            let exec = Exec::new(&dev, CPU_ONLY);
            let (r, calls) = dev.record(|| call(&exec, None, 4, &mut bufs));
            assert!(matches!(&r, Err(e) if *e == error), "{k} {error:?}: {r:?}");
            // 失敗した呼び出しで止まり、後の呼び出しも流し直しもしない。
            assert_eq!(calls, expected_calls(&bufs, 8)[..=k], "{k} {error:?}");
            assert_eq!(contents(&dev, &bufs), before, "{k} {error:?}");
        }
    }
}

#[test]
fn short_buffer_is_rejected_by_the_lower_layer() {
    let n = 4usize;
    for short in 0..4 {
        let dev = MemoryProbe::new();
        let mut bufs = small(&dev, n);
        let usage = bufs[short].usage();
        bufs[short] = dev.buffer(usage, &[SENTINEL; 7]);
        let before = contents(&dev, &bufs);
        let exec = Exec::new(&dev, CPU_ONLY);
        let (r, calls) = dev.record(|| call(&exec, None, n as u64, &mut bufs));
        let direct = if short < 3 {
            dev.download_blocking(&bufs[short], 0, 8).err()
        } else {
            dev.upload(&bufs[short], 0, &[0; 8]).err()
        };
        assert!(matches!(direct, Some(ContractError::InvalidArgument(_))));
        assert_eq!(r.err(), direct, "{short}");
        assert_eq!(calls.len(), short + 1, "{short}");
        assert_eq!(contents(&dev, &bufs), before, "{short}");
    }
}

#[test]
fn missing_usage_is_rejected_by_the_lower_layer() {
    for lacking in 0..4 {
        let dev = MemoryProbe::new();
        let mut bufs = small(&dev, 4);
        // 入力から読み出し、出力から書き込みの用途だけを外す。ほかの用途は残す。
        let usage = if lacking < 3 {
            BufferUsage::STORAGE | BufferUsage::UPLOAD
        } else {
            BufferUsage::STORAGE | BufferUsage::DOWNLOAD
        };
        bufs[lacking] = dev.buffer(usage, &[SENTINEL; 8]);
        let before = contents(&dev, &bufs);
        let exec = Exec::new(&dev, CPU_ONLY);
        let (r, calls) = dev.record(|| call(&exec, None, 4, &mut bufs));
        let name = if lacking < 3 { "DOWNLOAD" } else { "UPLOAD" };
        assert!(
            matches!(&r, Err(ContractError::InvalidArgument(m)) if m.contains(name)),
            "{lacking}: {r:?}"
        );
        assert_eq!(calls.len(), lacking + 1, "{lacking}");
        assert_eq!(contents(&dev, &bufs), before, "{lacking}");
    }
}

#[test]
fn buffer_of_another_device_is_a_device_mismatch() {
    for foreign in 0..4 {
        let (dev, other) = (MemoryProbe::new(), MemoryProbe::new());
        let mut bufs = small(&dev, 4);
        let mut theirs = small(&other, 4);
        std::mem::swap(&mut bufs[foreign], &mut theirs[foreign]);
        let exec = Exec::new(&dev, CPU_ONLY);
        let (r, calls) = dev.record(|| call(&exec, None, 4, &mut bufs));
        assert!(
            matches!(r, Err(ContractError::DeviceMismatch)),
            "{foreign}: {r:?}"
        );
        assert_eq!(calls.len(), foreign + 1, "{foreign}");
        // 出力は、別の device の buffer を渡したときも変わらない。
        let out_owner = if foreign == 3 { &other } else { &dev };
        assert_eq!(out_owner.contents(&bufs[3]), [SENTINEL; 8], "{foreign}");
    }
}

#[test]
fn readback_of_another_length_is_an_error() {
    for len in [0, 2, 7, 9, 10] {
        let dev = MemoryProbe::new();
        let mut bufs = small(&dev, 4);
        dev.set_readback_len(len);
        let exec = Exec::new(&dev, CPU_ONLY);
        let (r, calls) = dev.record(|| call(&exec, None, 4, &mut bufs));
        assert!(
            matches!(
                r,
                Err(ContractError::BackendFailure {
                    op: "download_blocking",
                    backend: BackendKind::Vulkan,
                    ..
                })
            ),
            "{len}: {r:?}"
        );
        assert_eq!(calls.len(), 1, "{len}");
        assert_eq!(dev.contents(&bufs[3]), [SENTINEL; 8], "{len}");
    }
}

#[test]
fn other_routes_and_rejected_lengths_do_not_touch_memory() {
    let opt = |g, c| {
        Some(OptIn {
            allow_gpu_emulated: g,
            allow_cpu: c,
        })
    };
    let dev = MemoryProbe::new();
    let mut bufs = small(&dev, 4);
    let exec = Exec::deny_by_default(&dev);

    // 既定の印と、どちらも許さない上書きでは CPU で計算しない。
    for over in [None, opt(false, false)] {
        let (r, calls) = dev.record(|| call(&exec, over, 4, &mut bufs));
        assert!(matches!(r, Ok(Outcome::Unavailable { .. })), "{r:?}");
        assert_eq!(calls, []);
    }
    // `GpuEmulated` が先に決まる印では、`allow_cpu` が立っていても CPU に移らない。
    for over in [opt(true, false), opt(true, true)] {
        let (r, calls) = dev.record(|| call(&exec, over, 4, &mut bufs));
        assert!(
            matches!(r, Err(ContractError::Unsupported { op: "f16_fma", .. })),
            "{r:?}"
        );
        assert_eq!(calls, []);
    }
    // 長さの拒否は、CPU を許す印でも下-1 に届かない。
    for n in [0, u64::MAX / 2, u64::MAX] {
        let (r, calls) = dev.record(|| call(&exec, opt(false, true), n, &mut bufs));
        assert!(
            matches!(r, Err(ContractError::InvalidArgument(_))),
            "{n}: {r:?}"
        );
        assert_eq!(calls, []);
    }
    assert_eq!(dev.contents(&bufs[3]), [SENTINEL; 8]);
    assert_eq!(dev.queue_calls(), 0);
}
