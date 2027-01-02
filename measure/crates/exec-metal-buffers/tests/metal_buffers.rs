//! Metal の device の buffer を下-2 の `f16_fma`・`subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add` に渡す
//! （TASK-260）。device に触るので `#[ignore]`。macOS 以外では 0 件。投入はしない。
//! 置き場の説明は docs/exec-device-cpu-route.md。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::parity::fallback_inputs::{
    ATOMIC_ADD_OUTPUT_COUNTS, F16FmaInputs, FALLBACK_LENGTHS, generate_atomic_add_ag,
    generate_atomic_add_as, generate_atomic_add_ax, generate_f16_fma_r, generate_f16_fma_s,
    generate_subgroup_sum_f32_fg, generate_subgroup_sum_f32_fs, generate_subgroup_sum_f32_fx,
    generate_subgroup_sum_u32_u,
};
use fandhe_silicon_exec::{
    AtomicAddOperands, DenormalInjection, Exec, F16FmaOperands, OpId, OptIn, Outcome, Route,
    RouteReport, SubgroupSumF32Operands, SubgroupSumU32Operands, UnavailableReason,
};
use measure_exec_metal_buffers::{check_unchanged, check_written};

const CPU_ONLY: OptIn = OptIn {
    allow_gpu_emulated: false,
    allow_cpu: true,
};
/// 出力の buffer に先に入れておくバイト。
const SENTINEL: u8 = 0xA5;
/// 出力の buffer の、書く範囲の後ろに足すバイト数。
const MARGIN: usize = 16;

/// 呼ぶ入口。
#[derive(Clone, Copy, Debug)]
enum Entry {
    F16Fma,
    SumU32,
    SumF32,
    /// `atomic_add`。値は出力の数 `m`。
    Atomic(u64),
}

/// 4 つの入口と、読むバイト数と書くバイト数が違う要素数。
const SMALL: [(Entry, usize); 4] = [
    (Entry::F16Fma, 257),
    (Entry::SumU32, 257),
    (Entry::SumF32, 257),
    (Entry::Atomic(3), 5),
];

impl Entry {
    fn op(self) -> OpId {
        match self {
            Entry::F16Fma => OpId::F16Fma,
            Entry::SumU32 => OpId::SubgroupSumU32,
            Entry::SumF32 => OpId::SubgroupSumF32,
            Entry::Atomic(_) => OpId::AtomicAdd,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Entry::F16Fma => "f16_fma",
            Entry::SumU32 => "subgroup_sum_u32",
            Entry::SumF32 => "subgroup_sum_f32",
            Entry::Atomic(_) => "atomic_add",
        }
    }

    /// 経路を選ぶときに f32 の非正規化数の判定を求めるか。
    fn needs_judgment(self) -> bool {
        matches!(self, Entry::SumF32 | Entry::Atomic(_))
    }

    /// 要素数 `n` の入力の列。1 列はリトルエンディアンのバイト列。
    fn inputs(self, n: usize) -> Vec<Vec<u8>> {
        match self {
            Entry::F16Fma => f16_columns(&generate_f16_fma_r(n).expect("r")),
            Entry::SumU32 | Entry::SumF32 | Entry::Atomic(_) => {
                vec![le32(&vec![1.0f32.to_bits(); n])]
            }
        }
    }

    /// 書くバイト数。
    fn out_bytes(self, n: usize) -> usize {
        match self {
            Entry::F16Fma => n * 2,
            Entry::SumU32 | Entry::SumF32 => n.div_ceil(256) * 4,
            Entry::Atomic(m) => m as usize * 4,
        }
    }

    /// device の形で呼ぶ。`bufs` は入力の列の順で、最後が出力。
    fn call_device(
        self,
        exec: &Exec<'_>,
        over: Option<OptIn>,
        n: u64,
        bufs: &mut [BufferHandle],
    ) -> Result<Outcome, ContractError> {
        match (self, bufs) {
            (Entry::F16Fma, [a, b, c, out]) => {
                exec.f16_fma(over, n, F16FmaOperands::Device { a, b, c, out })
            }
            (Entry::SumU32, [x, out]) => {
                exec.subgroup_sum_u32(over, n, SubgroupSumU32Operands::Device { x, out })
            }
            (Entry::SumF32, [x, out]) => {
                exec.subgroup_sum_f32(over, n, SubgroupSumF32Operands::Device { x, out })
            }
            (Entry::Atomic(m), [x, out]) => {
                exec.atomic_add(over, n, m, AtomicAddOperands::Device { x, out })
            }
            (_, bufs) => panic!("{self:?}: unexpected buffer count {}", bufs.len()),
        }
    }

    /// 同じ入力を host の形で計算し、報告と、出力のリトルエンディアンのバイト列を返す。
    fn call_host(
        self,
        exec: &Exec<'_>,
        over: Option<OptIn>,
        n: usize,
        inputs: &[Vec<u8>],
    ) -> (RouteReport, Vec<u8>) {
        let len = n as u64;
        let (r, out) = match (self, inputs) {
            (Entry::F16Fma, [a, b, c]) => {
                let (a, b, c) = (words16(a), words16(b), words16(c));
                let mut out = vec![0u16; n];
                let r = exec.f16_fma(
                    over,
                    len,
                    F16FmaOperands::Host {
                        a: &a,
                        b: &b,
                        c: &c,
                        out: &mut out,
                    },
                );
                (r, out.iter().flat_map(|v| v.to_le_bytes()).collect())
            }
            (Entry::SumU32, [x]) => {
                let x = words32(x);
                let mut out = vec![0u32; self.out_bytes(n) / 4];
                let operands = SubgroupSumU32Operands::Host {
                    x: &x,
                    out: &mut out,
                };
                let r = exec.subgroup_sum_u32(over, len, operands);
                (r, le32(&out))
            }
            (Entry::SumF32, [x]) => {
                let x = floats(x);
                let mut out = vec![0f32; self.out_bytes(n) / 4];
                let operands = SubgroupSumF32Operands::Host {
                    x: &x,
                    out: &mut out,
                };
                let r = exec.subgroup_sum_f32(over, len, operands);
                (r, le32(&bits(&out)))
            }
            (Entry::Atomic(m), [x]) => {
                let x = floats(x);
                let mut out = vec![0f32; m as usize];
                let operands = AtomicAddOperands::Host {
                    x: &x,
                    out: &mut out,
                };
                let r = exec.atomic_add(over, len, m, operands);
                (r, le32(&bits(&out)))
            }
            _ => panic!("{self:?}: unexpected input count {}", inputs.len()),
        };
        let Ok(Outcome::Ran { report }) = r else {
            panic!("{self:?} {n}: {r:?}");
        };
        (report, out)
    }
}

fn f16_columns(inputs: &F16FmaInputs) -> Vec<Vec<u8>> {
    [&inputs.a, &inputs.b, &inputs.c]
        .map(|col| col.iter().flat_map(|v| v.to_le_bytes()).collect())
        .to_vec()
}

fn le32(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|v| v.to_bits()).collect()
}

fn words16(bytes: &[u8]) -> Vec<u16> {
    let (words, _) = bytes.as_chunks::<2>();
    words.iter().map(|w| u16::from_le_bytes(*w)).collect()
}

fn words32(bytes: &[u8]) -> Vec<u32> {
    let (words, _) = bytes.as_chunks::<4>();
    words.iter().map(|w| u32::from_le_bytes(*w)).collect()
}

fn floats(bytes: &[u8]) -> Vec<f32> {
    words32(bytes).into_iter().map(f32::from_bits).collect()
}

fn device() -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("metal device: {e:?}"),
    }
}

/// `bytes` を入れた buffer を作る。
fn buffer(dev: &dyn Device, bytes: &[u8]) -> BufferHandle {
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let memory = dev.memory();
    let buf = memory
        .allocate(bytes.len() as u64, usage)
        .expect("allocate");
    memory.upload(&buf, 0, bytes).expect("upload");
    buf
}

fn read(dev: &dyn Device, buf: &BufferHandle) -> Vec<u8> {
    dev.memory()
        .download_blocking(buf, 0, buf.size())
        .expect("download")
}

/// 入力の列と、`SENTINEL` で埋めた出力の、buffer に入れる前の中身。最後が出力。
fn columns(entry: Entry, n: usize, inputs: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut columns = inputs.to_vec();
    columns.push(vec![SENTINEL; entry.out_bytes(n) + MARGIN]);
    columns
}

fn buffers(dev: &dyn Device, columns: &[Vec<u8>]) -> Vec<BufferHandle> {
    columns.iter().map(|c| buffer(dev, c)).collect()
}

fn assert_all_unchanged(dev: &dyn Device, bufs: &[BufferHandle], before: &[Vec<u8>], tag: &str) {
    assert_eq!(bufs.len(), before.len(), "{tag}");
    for (i, (buf, before)) in bufs.iter().zip(before).enumerate() {
        check_unchanged(&read(dev, buf), before)
            .unwrap_or_else(|e| panic!("{tag}: buffer {i}: {e}"));
    }
}

/// `Native` を外して device の形で 1 回呼び、出力・入力の不変・範囲の外の不変・報告を、host の形と照らす。
fn check_against_host_form(dev: &dyn Device, entry: Entry, n: usize, inputs: &[Vec<u8>]) {
    let tag = format!("{entry:?} n {n}");
    let exec = Exec::deny_by_default(dev).force_unsupported(entry.op());
    let before = columns(entry, n, inputs);
    let mut bufs = buffers(dev, &before);
    let r = entry.call_device(&exec, Some(CPU_ONLY), n as u64, &mut bufs);
    let Ok(Outcome::Ran { report }) = r else {
        panic!("{tag}: {r:?}");
    };
    assert_eq!(report.route, Some(Route::Cpu), "{tag}");
    assert_eq!(
        report.native_reason,
        Some(UnavailableReason::ForcedUnsupported),
        "{tag}"
    );

    let (host_report, host_out) = entry.call_host(&exec, Some(CPU_ONLY), n, inputs);
    assert_eq!(report, host_report, "{tag}");
    assert_eq!(host_out.len(), entry.out_bytes(n), "{tag}");
    let out = bufs.len() - 1;
    assert_all_unchanged(dev, &bufs[..out], &before[..out], &tag);
    check_written(&read(dev, &bufs[out]), &host_out, SENTINEL)
        .unwrap_or_else(|e| panic!("{tag}: output: {e}"));
    for buf in bufs {
        dev.memory().free(buf);
    }
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn output_of_the_cpu_route_matches_the_host_form() {
    let dev = device();
    let d = dev.as_ref();
    let s = generate_f16_fma_s().expect("s");
    check_against_host_form(d, Entry::F16Fma, s.a.len(), &f16_columns(&s));
    for n in FALLBACK_LENGTHS {
        check_against_host_form(d, Entry::F16Fma, n, &Entry::F16Fma.inputs(n));
        let u = generate_subgroup_sum_u32_u(n).expect("u");
        check_against_host_form(d, Entry::SumU32, n, &[le32(&u)]);
        for x in [
            generate_subgroup_sum_f32_fx(n).expect("fx"),
            generate_subgroup_sum_f32_fg(n).expect("fg"),
            generate_subgroup_sum_f32_fs(n).expect("fs"),
        ] {
            check_against_host_form(d, Entry::SumF32, n, &[le32(&bits(&x))]);
        }
        for m in ATOMIC_ADD_OUTPUT_COUNTS {
            for x in [
                generate_atomic_add_ax(n).expect("ax"),
                generate_atomic_add_ag(n).expect("ag"),
                generate_atomic_add_as(n, m).expect("as"),
            ] {
                check_against_host_form(d, Entry::Atomic(m as u64), n, &[le32(&bits(&x))]);
            }
        }
    }
}

/// `Native` を外さないと、CPU を許す印でも `Native` に決まり、device の形は `Unsupported` になる。
///
/// f32 の 2 つの入口は、`Native` の非正規化数の判定を差し込む。差し込まないと判定の試しの実行が
/// 投入の経路に入るので、この試験ではその経路を通さない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn native_route_is_unsupported_and_leaves_every_buffer() {
    let dev = device();
    let d = dev.as_ref();
    for (entry, n) in SMALL {
        let tag = format!("{entry:?}");
        let mut exec = Exec::new(d, CPU_ONLY);
        if entry.needs_judgment() {
            exec = exec.inject_denormal(entry.op(), Route::Native, DenormalInjection::Preserve);
        }
        let route = exec.query_route(entry.op(), None).map(|r| r.route);
        assert_eq!(route, Ok(Some(Route::Native)), "{tag}");
        let before = columns(entry, n, &entry.inputs(n));
        let mut bufs = buffers(d, &before);
        let r = entry.call_device(&exec, None, n as u64, &mut bufs);
        assert_eq!(
            r.err(),
            Some(ContractError::Unsupported {
                op: entry.name(),
                backend: BackendKind::Metal,
            }),
            "{tag}"
        );
        assert_all_unchanged(d, &bufs, &before, &tag);
    }
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn buffer_of_another_device_is_a_device_mismatch() {
    let (dev, other) = (device(), device());
    let (d, o) = (dev.as_ref(), other.as_ref());
    for (entry, n) in SMALL {
        let before = columns(entry, n, &entry.inputs(n));
        for foreign in 0..before.len() {
            let tag = format!("{entry:?} foreign {foreign}");
            let exec = Exec::deny_by_default(d).force_unsupported(entry.op());
            let mut bufs = buffers(d, &before);
            let replaced = std::mem::replace(&mut bufs[foreign], buffer(o, &before[foreign]));
            d.memory().free(replaced);
            let r = entry.call_device(&exec, Some(CPU_ONLY), n as u64, &mut bufs);
            assert!(
                matches!(r, Err(ContractError::DeviceMismatch)),
                "{tag}: {r:?}"
            );
            for (i, (buf, before)) in bufs.iter().zip(&before).enumerate() {
                let owner = if i == foreign { o } else { d };
                check_unchanged(&read(owner, buf), before)
                    .unwrap_or_else(|e| panic!("{tag}: buffer {i}: {e}"));
            }
        }
    }
}
