//! 下-2 の `subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add` に device の buffer を渡し、経路が `Route::Cpu` のときの
//! 出力・報告・下-1 の呼び出しの列・失敗の受け渡しを確かめる（TASK-260）。
//! feature `native-blocking-wait` のビルドにだけ在る（`Cargo.toml` の `[[test]]`）。
//! 3 つの入口に同じ照らしを当てる。置き場の説明は docs/exec-device-cpu-route.md。

mod common;

use common::memory_probe::{MemCall, MemoryProbe};
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps};
use fandhe_silicon_core::parity::fallback_inputs::{
    ATOMIC_ADD_OUTPUT_COUNTS, FALLBACK_LENGTHS, generate_atomic_add_ag, generate_atomic_add_as,
    generate_atomic_add_ax, generate_subgroup_sum_f32_fg, generate_subgroup_sum_f32_fs,
    generate_subgroup_sum_f32_fx, generate_subgroup_sum_u32_u,
};
#[cfg(feature = "fault-injection")]
use fandhe_silicon_exec::DenormalInjection;
use fandhe_silicon_exec::{
    AtomicAddOperands, Exec, OpId, OptIn, Outcome, Route, RouteReport, SubgroupSumF32Operands,
    SubgroupSumU32Operands,
};

const CPU_ONLY: OptIn = OptIn {
    allow_gpu_emulated: false,
    allow_cpu: true,
};
/// 出力の buffer に先に入れておくバイト。
const SENTINEL: u8 = 0xA5;

/// 呼ぶ入口。
#[derive(Clone, Copy, Debug)]
enum Entry {
    SumU32,
    SumF32,
    /// `atomic_add`。値は出力の数 `m`。
    Atomic(u64),
}

/// 3 つの入口と、読むバイト数と書くバイト数が違う要素数。
const SMALL: [(Entry, u64); 3] = [
    (Entry::SumU32, 257),
    (Entry::SumF32, 257),
    (Entry::Atomic(3), 5),
];

impl Entry {
    fn op(self) -> OpId {
        match self {
            Entry::SumU32 => OpId::SubgroupSumU32,
            Entry::SumF32 => OpId::SubgroupSumF32,
            Entry::Atomic(_) => OpId::AtomicAdd,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Entry::SumU32 => "subgroup_sum_u32",
            Entry::SumF32 => "subgroup_sum_f32",
            Entry::Atomic(_) => "atomic_add",
        }
    }

    /// 出力の要素数。
    fn out_len(self, n: u64) -> u64 {
        match self {
            Entry::SumU32 | Entry::SumF32 => n.div_ceil(256),
            Entry::Atomic(m) => m,
        }
    }

    /// device の形で呼ぶ。`bufs` は `x`・`out` の順。
    fn call_device(
        self,
        exec: &Exec<'_>,
        over: Option<OptIn>,
        n: u64,
        bufs: &mut [BufferHandle; 2],
    ) -> Result<Outcome, ContractError> {
        let [x, out] = bufs;
        match self {
            Entry::SumU32 => {
                exec.subgroup_sum_u32(over, n, SubgroupSumU32Operands::Device { x, out })
            }
            Entry::SumF32 => {
                exec.subgroup_sum_f32(over, n, SubgroupSumF32Operands::Device { x, out })
            }
            Entry::Atomic(m) => exec.atomic_add(over, n, m, AtomicAddOperands::Device { x, out }),
        }
    }

    /// 同じ入力を host の形で計算し、報告と、出力のリトルエンディアンのバイト列を返す。`words` は要素のビット列。
    fn call_host(
        self,
        exec: &Exec<'_>,
        over: Option<OptIn>,
        words: &[u32],
    ) -> (RouteReport, Vec<u8>) {
        let n = words.len() as u64;
        let out_len = self.out_len(n) as usize;
        let x: Vec<f32> = words.iter().map(|w| f32::from_bits(*w)).collect();
        let (mut u, mut f) = (vec![0u32; out_len], vec![0f32; out_len]);
        let r = match self {
            Entry::SumU32 => {
                let out = &mut u;
                exec.subgroup_sum_u32(over, n, SubgroupSumU32Operands::Host { x: words, out })
            }
            Entry::SumF32 => {
                let out = &mut f;
                exec.subgroup_sum_f32(over, n, SubgroupSumF32Operands::Host { x: &x, out })
            }
            Entry::Atomic(m) => {
                let out = &mut f;
                exec.atomic_add(over, n, m, AtomicAddOperands::Host { x: &x, out })
            }
        };
        let Ok(Outcome::Ran { report }) = r else {
            panic!("{self:?} {n}: {r:?}");
        };
        let out = match self {
            Entry::SumU32 => le(&u),
            _ => le(&bits(&f)),
        };
        (report, out)
    }
}

fn le(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|v| v.to_bits()).collect()
}

/// `x`・`out` の順の 2 つの buffer。入力は読み出し、出力は書き込みの用途だけを足す。
fn buffers(dev: &MemoryProbe, x: &[u8], out: &[u8]) -> [BufferHandle; 2] {
    [
        dev.buffer(BufferUsage::STORAGE | BufferUsage::DOWNLOAD, x),
        dev.buffer(BufferUsage::STORAGE | BufferUsage::UPLOAD, out),
    ]
}

/// 要素がすべて 1.0 のビット列の `x` と、`SENTINEL` で埋めた `out`。
fn small(dev: &MemoryProbe, entry: Entry, n: u64) -> [BufferHandle; 2] {
    let x = le(&vec![1.0f32.to_bits(); n as usize]);
    buffers(dev, &x, &vec![SENTINEL; entry.out_len(n) as usize * 4])
}

fn contents(dev: &MemoryProbe, bufs: &[BufferHandle; 2]) -> [Vec<u8>; 2] {
    [dev.contents(&bufs[0]), dev.contents(&bufs[1])]
}

/// 成功した呼び出しの下-1 の呼び出しの列: `x` を 1 回読み、`out` に 1 回書く。
fn expected_calls(entry: Entry, n: u64, bufs: &[BufferHandle; 2]) -> Vec<MemCall> {
    vec![
        MemCall::Download {
            buffer: bufs[0].__backend_id(),
            offset: 0,
            byte_len: n * 4,
        },
        MemCall::Upload {
            buffer: bufs[1].__backend_id(),
            offset: 0,
            byte_len: entry.out_len(n) * 4,
        },
    ]
}

/// 経路を `Route::Cpu` に選ばせる組。
#[derive(Clone, Copy, Debug)]
enum Mode {
    /// `Exec::new` に印を渡す。
    New,
    /// `Exec::deny_by_default` に、呼び出しごとの上書きで印を渡す。
    Override,
    /// `Route::Native` を外す指定を付け、呼び出しごとの上書きで印を渡す。
    #[cfg(feature = "fault-injection")]
    Forced,
    /// `Route::Cpu` の非正規化数の判定に `FlushToZero` を差し込み、呼び出しごとの上書きで印を渡す。
    #[cfg(feature = "fault-injection")]
    Injected,
}

const MODES: &[Mode] = &[
    Mode::New,
    Mode::Override,
    #[cfg(feature = "fault-injection")]
    Mode::Forced,
    #[cfg(feature = "fault-injection")]
    Mode::Injected,
];

fn make_exec(dev: &MemoryProbe, mode: Mode, op: OpId) -> (Exec<'_>, Option<OptIn>) {
    let _ = op;
    let exec = Exec::deny_by_default(dev);
    match mode {
        Mode::New => (Exec::new(dev, CPU_ONLY), None),
        Mode::Override => (exec, Some(CPU_ONLY)),
        #[cfg(feature = "fault-injection")]
        Mode::Forced => (exec.force_unsupported(op), Some(CPU_ONLY)),
        #[cfg(feature = "fault-injection")]
        Mode::Injected => (
            exec.inject_denormal(op, Route::Cpu, DenormalInjection::FlushToZero),
            Some(CPU_ONLY),
        ),
    }
}

/// device の形で 1 回呼び、出力・入力の不変・報告・下-1 の呼び出しの列を、host の形と照らす。
fn check_against_host_form(entry: Entry, words: &[u32], mode: Mode) {
    let n = words.len() as u64;
    let tag = format!("{entry:?} n {n} {mode:?}");
    let x = le(words);
    let dev = MemoryProbe::new();
    let mut bufs = buffers(&dev, &x, &vec![SENTINEL; entry.out_len(n) as usize * 4]);
    let (exec, over) = make_exec(&dev, mode, entry.op());
    let (r, calls) = dev.record(|| entry.call_device(&exec, over, n, &mut bufs));
    let Ok(Outcome::Ran { report }) = r else {
        panic!("{tag}: {r:?}");
    };
    assert_eq!(report.route, Some(Route::Cpu), "{tag}");
    assert_eq!(exec.query_route(entry.op(), over), Ok(report), "{tag}");
    assert_eq!(calls, expected_calls(entry, n, &bufs), "{tag}");
    assert_eq!(dev.queue_calls(), 0, "{tag}");

    let host_dev = MemoryProbe::new();
    let (host_exec, over) = make_exec(&host_dev, mode, entry.op());
    let (host_report, host_out) = entry.call_host(&host_exec, over, words);
    assert_eq!(report, host_report, "{tag}");
    let [x_after, out] = contents(&dev, &bufs);
    assert!(x_after == x, "{tag}: input changed");
    assert!(out == host_out, "{tag}: output differs");
}

#[test]
fn output_and_report_match_the_host_form() {
    // BUILD-60
    for n in FALLBACK_LENGTHS {
        let u = generate_subgroup_sum_u32_u(n).expect("u");
        check_against_host_form(Entry::SumU32, &u, Mode::New);
        for x in [
            generate_subgroup_sum_f32_fx(n).expect("fx"),
            generate_subgroup_sum_f32_fg(n).expect("fg"),
            generate_subgroup_sum_f32_fs(n).expect("fs"),
        ] {
            check_against_host_form(Entry::SumF32, &bits(&x), Mode::New);
        }
        for m in ATOMIC_ADD_OUTPUT_COUNTS {
            for x in [
                generate_atomic_add_ax(n).expect("ax"),
                generate_atomic_add_ag(n).expect("ag"),
                generate_atomic_add_as(n, m).expect("as"),
            ] {
                check_against_host_form(Entry::Atomic(m as u64), &bits(&x), Mode::New);
            }
        }
    }
    // 印の渡し方と、経路の選び方への差し込み。
    let x = bits(&generate_subgroup_sum_f32_fs(1000).expect("fs"));
    for mode in MODES {
        for entry in [Entry::SumU32, Entry::SumF32, Entry::Atomic(64)] {
            check_against_host_form(entry, &x, *mode);
        }
    }
}

#[test]
fn elements_are_little_endian_and_start_at_the_first_byte() {
    // x は f32 なら 1.5・2.25・0.5 で、4 要素目は使わない。どの入口も 3 要素より大きい buffer を渡す。
    const X: [u8; 16] = [
        0x00, 0x00, 0xC0, 0x3F, //
        0x00, 0x00, 0x10, 0x40, //
        0x00, 0x00, 0x00, 0x3F, //
        0xFF, 0xFF, 0xFF, 0xFF,
    ];
    let cases: [(Entry, &[u8]); 3] = [
        // 0x3FC0_0000 + 0x4010_0000 + 0x3F00_0000 = 0xBED0_0000
        (Entry::SumU32, &[0x00, 0x00, 0xD0, 0xBE]),
        // 4.25
        (Entry::SumF32, &[0x00, 0x00, 0x88, 0x40]),
        // 1.5 + 0.5 = 2.0 と 2.25
        (
            Entry::Atomic(2),
            &[0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x10, 0x40],
        ),
    ];
    for (entry, expected) in cases {
        let dev = MemoryProbe::new();
        let mut bufs = buffers(&dev, &X, &[SENTINEL; 12]);
        let exec = Exec::new(&dev, CPU_ONLY);
        let (r, calls) = dev.record(|| entry.call_device(&exec, None, 3, &mut bufs));
        assert!(matches!(r, Ok(Outcome::Ran { .. })), "{entry:?}: {r:?}");
        assert_eq!(calls, expected_calls(entry, 3, &bufs), "{entry:?}");
        let mut out = [SENTINEL; 12];
        out[..expected.len()].copy_from_slice(expected);
        assert_eq!(contents(&dev, &bufs), [X.to_vec(), out.to_vec()]);
    }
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
    for (entry, n) in SMALL {
        for error in &errors {
            for k in 0..2 {
                let dev = MemoryProbe::new();
                let mut bufs = small(&dev, entry, n);
                let before = contents(&dev, &bufs);
                dev.fail_at(k, error.clone());
                let exec = Exec::new(&dev, CPU_ONLY);
                let (r, calls) = dev.record(|| entry.call_device(&exec, None, n, &mut bufs));
                let tag = format!("{entry:?} {k} {error:?}");
                assert!(matches!(&r, Err(e) if e == error), "{tag}: {r:?}");
                // 失敗した呼び出しで止まり、後の呼び出しも流し直しもしない。
                assert_eq!(calls, expected_calls(entry, n, &bufs)[..=k], "{tag}");
                assert_eq!(contents(&dev, &bufs), before, "{tag}");
            }
        }
    }
}

#[test]
fn short_buffer_is_rejected_by_the_lower_layer() {
    for (entry, n) in SMALL {
        for short in 0..2 {
            let dev = MemoryProbe::new();
            let mut bufs = small(&dev, entry, n);
            let byte_len = [n * 4, entry.out_len(n) * 4][short];
            let usage = bufs[short].usage();
            bufs[short] = dev.buffer(usage, &vec![SENTINEL; byte_len as usize - 1]);
            let before = contents(&dev, &bufs);
            let exec = Exec::new(&dev, CPU_ONLY);
            let (r, calls) = dev.record(|| entry.call_device(&exec, None, n, &mut bufs));
            let direct = if short == 0 {
                dev.download_blocking(&bufs[0], 0, byte_len).err()
            } else {
                dev.upload(&bufs[1], 0, &vec![0; byte_len as usize]).err()
            };
            assert!(matches!(direct, Some(ContractError::InvalidArgument(_))));
            assert_eq!(r.err(), direct, "{entry:?} {short}");
            assert_eq!(calls.len(), short + 1, "{entry:?} {short}");
            assert_eq!(contents(&dev, &bufs), before, "{entry:?} {short}");
        }
    }
}

#[test]
fn missing_usage_is_rejected_by_the_lower_layer() {
    // 入力から読み出し、出力から書き込みの用途だけを外す。ほかの用途は残す。
    let lacks = [
        (BufferUsage::STORAGE | BufferUsage::UPLOAD, "DOWNLOAD"),
        (BufferUsage::STORAGE | BufferUsage::DOWNLOAD, "UPLOAD"),
    ];
    for (entry, n) in SMALL {
        for (lacking, (usage, name)) in lacks.into_iter().enumerate() {
            let dev = MemoryProbe::new();
            let mut bufs = small(&dev, entry, n);
            let before = contents(&dev, &bufs);
            bufs[lacking] = dev.buffer(usage, &before[lacking]);
            let exec = Exec::new(&dev, CPU_ONLY);
            let (r, calls) = dev.record(|| entry.call_device(&exec, None, n, &mut bufs));
            assert!(
                matches!(&r, Err(ContractError::InvalidArgument(m)) if m.contains(name)),
                "{entry:?} {lacking}: {r:?}"
            );
            assert_eq!(calls.len(), lacking + 1, "{entry:?} {lacking}");
            assert_eq!(contents(&dev, &bufs), before, "{entry:?} {lacking}");
        }
    }
}

#[test]
fn buffer_of_another_device_is_a_device_mismatch() {
    for (entry, n) in SMALL {
        for foreign in 0..2 {
            let (dev, other) = (MemoryProbe::new(), MemoryProbe::new());
            let mut bufs = small(&dev, entry, n);
            let mut theirs = small(&other, entry, n);
            let before = contents(&dev, &bufs);
            std::mem::swap(&mut bufs[foreign], &mut theirs[foreign]);
            let exec = Exec::new(&dev, CPU_ONLY);
            let (r, calls) = dev.record(|| entry.call_device(&exec, None, n, &mut bufs));
            assert!(
                matches!(r, Err(ContractError::DeviceMismatch)),
                "{entry:?} {foreign}: {r:?}"
            );
            assert_eq!(calls.len(), foreign + 1, "{entry:?} {foreign}");
            // 出力は、別の device の buffer を渡したときも変わらない。
            let out_owner = if foreign == 1 { &other } else { &dev };
            assert_eq!(
                out_owner.contents(&bufs[1]),
                before[1],
                "{entry:?} {foreign}"
            );
        }
    }
}

#[test]
fn readback_of_another_length_is_an_error() {
    for (entry, n) in SMALL {
        let exact = n as usize * 4;
        for len in [0, 4, exact - 1, exact + 1, exact + 4] {
            let dev = MemoryProbe::new();
            let mut bufs = small(&dev, entry, n);
            let before = contents(&dev, &bufs);
            dev.set_readback_len(len);
            let exec = Exec::new(&dev, CPU_ONLY);
            let (r, calls) = dev.record(|| entry.call_device(&exec, None, n, &mut bufs));
            assert!(
                matches!(
                    r,
                    Err(ContractError::BackendFailure {
                        op: "download_blocking",
                        backend: BackendKind::Vulkan,
                        ..
                    })
                ),
                "{entry:?} {len}: {r:?}"
            );
            assert_eq!(calls.len(), 1, "{entry:?} {len}");
            assert_eq!(contents(&dev, &bufs), before, "{entry:?} {len}");
        }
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
    for (entry, n) in SMALL {
        let dev = MemoryProbe::new();
        let mut bufs = small(&dev, entry, n);
        let before = contents(&dev, &bufs);
        let exec = Exec::deny_by_default(&dev);

        // 既定の印と、どちらも許さない上書きでは CPU で計算しない。
        for over in [None, opt(false, false)] {
            let (r, calls) = dev.record(|| entry.call_device(&exec, over, n, &mut bufs));
            assert!(
                matches!(r, Ok(Outcome::Unavailable { .. })),
                "{entry:?}: {r:?}"
            );
            assert_eq!(calls, []);
        }
        // `GpuEmulated` が先に決まる印では、`allow_cpu` が立っていても CPU に移らない。
        // f32 の 2 つの入口は、`GpuEmulated` の非正規化数の判定が `Err` になる。
        for over in [opt(true, false), opt(true, true)] {
            let (r, calls) = dev.record(|| entry.call_device(&exec, over, n, &mut bufs));
            assert!(
                matches!(r, Err(ContractError::Unsupported { op, .. }) if op == entry.name()),
                "{entry:?}: {r:?}"
            );
            assert_eq!(calls, []);
        }
        // 長さの拒否は、CPU を許す印でも下-1 に届かない。
        let mut rejected = vec![(entry, 0), (entry, u64::MAX / 4), (entry, u64::MAX)];
        if let Entry::Atomic(_) = entry {
            rejected.extend([0, u64::MAX / 4, u64::MAX].map(|m| (Entry::Atomic(m), n)));
        }
        for (entry, n) in rejected {
            let (r, calls) =
                dev.record(|| entry.call_device(&exec, opt(false, true), n, &mut bufs));
            assert!(
                matches!(r, Err(ContractError::InvalidArgument(_))),
                "{entry:?} {n}: {r:?}"
            );
            assert_eq!(calls, []);
        }
        assert_eq!(contents(&dev, &bufs), before, "{entry:?}");
        assert_eq!(dev.queue_calls(), 0);
    }
}
