//! 複素数の 12 演算を CUDA の device で照らす試験（TASK-2803 のポインタ）。
//!
//! device の要る試験は ignore 属性付き。期待値は `parity::complex_reference` の CPU 参照。
//! 出力は番兵で埋めたバッファの途中に束縛し、読み戻すたびに範囲の前後が変わらないことも照らす。
//! ignore 属性の無い試験は、判定の関数と入力の生成を device なしで確かめる。

use super::*;
use fandhe_silicon_core::complex::{
    Complex32, ComplexBinary16, ComplexBuffer, ComplexClass, ComplexOp, ComplexOps,
    ComplexPrecision, complex_feature,
};
use fandhe_silicon_core::execution::DType;
use fandhe_silicon_core::parity::binary16::{binary16_bits_to_f32, f32_to_binary16_bits};
use fandhe_silicon_core::parity::complex_reference::{self as reference, ComplexArithmetic};

/// 照らす要素数。
const SIZES: [usize; 5] = [1, 255, 256, 257, 65_537];
/// 出力の範囲の前後を埋めるバイト。
const GUARD: u8 = 0xA5;
/// 束縛の offset を、1 要素の大きさの何倍にするか（奇数）。
const OFFSET_ELEMENTS: usize = 3;

const PARTS_OPS: [ComplexOp; 5] = [
    ComplexOp::Real,
    ComplexOp::Imag,
    ComplexOp::FromParts,
    ComplexOp::Neg,
    ComplexOp::Conj,
];
const COMPARE_OPS: [ComplexOp; 2] = [ComplexOp::Eq, ComplexOp::Ne];
const MATH_OPS: [ComplexOp; 5] = [
    ComplexOp::Add,
    ComplexOp::Sub,
    ComplexOp::Mul,
    ComplexOp::Div,
    ComplexOp::Abs,
];

/// 試験で使う精度ごとの値の扱い。
trait Element: ComplexArithmetic {
    const PRECISION: ComplexPrecision;
    /// 四則と絶対値で許す差の、参照の絶対値に対する比。
    const FACTOR: f64;
    /// 格納の型の最小の正規化数。これより小さい差は通す。
    const MIN_NORMAL: f64;
    /// ±0・±∞・NaN・最小の非正規化数・最小の正規化数・最大の有限値・1。
    const SPECIALS: [Self::Real; 9];

    fn push_real(value: Self::Real, out: &mut Vec<u8>);
    /// 成分 1 つのバイト列を f64 に広げる。
    fn widen(component: &[u8]) -> f64;
    fn from_f32(value: f32) -> Self::Real;
    /// 成分の指数の範囲。`wide` でない要素は桁の近い値にする。
    fn exponents(wide: bool) -> (i32, i32);
}

impl Element for Complex32 {
    const PRECISION: ComplexPrecision = ComplexPrecision::F32;
    const FACTOR: f64 = 32.0 / (1u64 << 24) as f64;
    const MIN_NORMAL: f64 = f32::MIN_POSITIVE as f64;
    const SPECIALS: [f32; 9] = [
        0.0,
        -0.0,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        f32::from_bits(1),
        f32::MIN_POSITIVE,
        f32::MAX,
        1.0,
    ];

    fn push_real(value: f32, out: &mut Vec<u8>) {
        out.extend_from_slice(&value.to_le_bytes());
    }

    fn widen(component: &[u8]) -> f64 {
        f64::from(f32::from_le_bytes(component.try_into().expect("4 bytes")))
    }

    fn from_f32(value: f32) -> f32 {
        value
    }

    fn exponents(wide: bool) -> (i32, i32) {
        if wide { (-60, 59) } else { (-3, 2) }
    }
}

impl Element for ComplexBinary16 {
    const PRECISION: ComplexPrecision = ComplexPrecision::F16;
    const FACTOR: f64 = 32.0 / (1u64 << 24) as f64 + 2.0 / (1u64 << 11) as f64;
    const MIN_NORMAL: f64 = 1.0 / (1u64 << 14) as f64;
    const SPECIALS: [u16; 9] = [
        0x0000, 0x8000, 0x7c00, 0xfc00, 0x7e00, 0x0001, 0x0400, 0x7bff, 0x3c00,
    ];

    fn push_real(value: u16, out: &mut Vec<u8>) {
        out.extend_from_slice(&value.to_le_bytes());
    }

    fn widen(component: &[u8]) -> f64 {
        let bits = u16::from_le_bytes(component.try_into().expect("2 bytes"));
        f64::from(binary16_bits_to_f32(bits))
    }

    fn from_f32(value: f32) -> u16 {
        f32_to_binary16_bits(value)
    }

    fn exponents(_wide: bool) -> (i32, i32) {
        (-7, 5)
    }
}

/// 固定の混ぜ込み（splitmix64）。
fn mix(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// 符号・指数（`E::exponents` の範囲）・仮数を `seed` から決めた、0 でない有限の成分。
fn component<E: Element>(seed: u64, wide: bool) -> E::Real {
    let bits = mix(seed);
    let (low, high) = E::exponents(wide);
    let span = u64::try_from(high - low + 1).expect("span");
    let exponent = low + i32::try_from((bits >> 32) % span).expect("exponent");
    let biased = u32::try_from(127 + exponent).expect("biased exponent");
    let sign = u32::from(bits >> 63 == 1) << 31;
    let mantissa = u32::try_from(bits & 0x7F_FFFF).expect("mantissa");
    E::from_f32(f32::from_bits(sign | (biased << 23) | mantissa))
}

/// 決まった生成式の `n` 要素。`stream` が違えば違う列。
fn generated<E: Element>(stream: u64, n: usize) -> Vec<E> {
    (0..n as u64)
        .map(|i| {
            let (seed, wide) = ((stream << 40) + 2 * i, i.is_multiple_of(2));
            E::from_real_imag(component::<E>(seed, wide), component::<E>(seed + 1, wide))
        })
        .collect()
}

/// 特別な値を実部と虚部に置いた全部の要素。
fn special_elements<E: Element>() -> Vec<E> {
    E::SPECIALS
        .iter()
        .flat_map(|&re| E::SPECIALS.map(|im| E::from_real_imag(re, im)))
        .collect()
}

/// 特別な値の要素の全部の組。
fn special_pairs<E: Element>() -> Vec<(E, E)> {
    let all = special_elements::<E>();
    all.iter()
        .flat_map(|&a| all.iter().map(move |&b| (a, b)))
        .collect()
}

/// `pool` をくり返して `n` 要素の 2 列にする。
fn cycled<E: Element>(pool: &[(E, E)], n: usize) -> (Vec<E>, Vec<E>) {
    pool.iter().copied().cycle().take(n).unzip()
}

/// 特別な値の組と、生成した値の「同じ・実部だけ違う・虚部だけ違う」の組。
fn comparison_pool<E: Element>() -> Vec<(E, E)> {
    let (x, y) = (generated::<E>(1, 64), generated::<E>(2, 64));
    let mut pool = Vec::new();
    for (a, b) in x.into_iter().zip(y) {
        pool.push((a, a));
        pool.push((a, E::from_real_imag(b.real_part(), a.imag_part())));
        pool.push((a, E::from_real_imag(a.real_part(), b.imag_part())));
    }
    pool.extend(special_pairs::<E>());
    pool
}

fn real_bytes<E: Element>(values: &[E::Real]) -> Vec<u8> {
    let mut out = Vec::new();
    for &value in values {
        E::push_real(value, &mut out);
    }
    out
}

fn complex_bytes<E: Element>(values: &[E]) -> Vec<u8> {
    let mut out = Vec::new();
    for value in values {
        E::push_real(value.real_part(), &mut out);
        E::push_real(value.imag_part(), &mut out);
    }
    out
}

/// 演算の入力のバイト列と、CPU 参照の出力のバイト列。`FromParts` の入力は `a` の実部の列と虚部の列。
fn case<E: Element>(op: ComplexOp, a: &[E], b: &[E]) -> (Vec<Vec<u8>>, Vec<u8>) {
    let unary = || vec![complex_bytes(a)];
    let binary = || vec![complex_bytes(a), complex_bytes(b)];
    let truths = |v: Vec<bool>| v.into_iter().map(u8::from).collect();
    match op {
        ComplexOp::Real => (
            unary(),
            real_bytes::<E>(&reference::real_parts(a).expect("real")),
        ),
        ComplexOp::Imag => (
            unary(),
            real_bytes::<E>(&reference::imag_parts(a).expect("imag")),
        ),
        ComplexOp::FromParts => {
            let re = reference::real_parts(a).expect("real");
            let im = reference::imag_parts(a).expect("imag");
            let out = reference::from_parts::<E>(&re, &im).expect("from_parts");
            (
                vec![real_bytes::<E>(&re), real_bytes::<E>(&im)],
                complex_bytes(&out),
            )
        }
        ComplexOp::Eq => (binary(), truths(reference::equal(a, b).expect("eq"))),
        ComplexOp::Ne => (binary(), truths(reference::not_equal(a, b).expect("ne"))),
        ComplexOp::Add => (binary(), complex_bytes(&reference::add(a, b).expect("add"))),
        ComplexOp::Sub => (
            binary(),
            complex_bytes(&reference::subtract(a, b).expect("sub")),
        ),
        ComplexOp::Mul => (
            binary(),
            complex_bytes(&reference::multiply(a, b).expect("mul")),
        ),
        ComplexOp::Div => (
            binary(),
            complex_bytes(&reference::divide(a, b).expect("div")),
        ),
        ComplexOp::Neg => (unary(), complex_bytes(&reference::negate(a).expect("neg"))),
        ComplexOp::Conj => (
            unary(),
            complex_bytes(&reference::conjugate(a).expect("conj")),
        ),
        ComplexOp::Abs => (unary(), real_bytes::<E>(&reference::abs(a).expect("abs"))),
        other => panic!("{other:?} is not recorded"),
    }
}

/// 成分のバイト列を順に組にする。長さが違えば失敗。
fn components<'a>(
    actual: &'a [u8],
    expected: &'a [u8],
    size: usize,
) -> Result<impl Iterator<Item = (&'a [u8], &'a [u8])>, usize> {
    if actual.len() != expected.len() {
        return Err(0);
    }
    Ok(actual.chunks(size).zip(expected.chunks(size)))
}

/// 成分のビット列の一致（NaN どうしは一致）。外れれば最初の成分の番号。
fn judge_bits<E: Element>(actual: &[u8], expected: &[u8]) -> Result<(), usize> {
    let size = E::PRECISION.component_bytes() as usize;
    for (i, (a, e)) in components(actual, expected, size)?.enumerate() {
        if a != e && !(E::widen(a).is_nan() && E::widen(e).is_nan()) {
            return Err(i);
        }
    }
    Ok(())
}

/// 参照との差の大きさが許す範囲か。参照が有限で実際の値が NaN・無限大なら偽。
fn within<E: Element>(actual: (f64, f64), expected: (f64, f64)) -> bool {
    let difference = (actual.0 - expected.0).hypot(actual.1 - expected.1);
    difference < E::MIN_NORMAL || difference <= E::FACTOR * expected.0.hypot(expected.1)
}

/// 1 要素が `parts` 成分（複素数は 2、実数は 1）の列を、要素の差の大きさで判定する。
///
/// 外れれば最初の要素の番号。
fn judge_tolerance<E: Element>(actual: &[u8], expected: &[u8], parts: usize) -> Result<(), usize> {
    let size = E::PRECISION.component_bytes() as usize;
    let value = |bytes: &[u8]| {
        let first = E::widen(&bytes[..size]);
        let second = if parts == 2 {
            E::widen(&bytes[size..])
        } else {
            0.0
        };
        (first, second)
    };
    for (i, (a, e)) in components(actual, expected, size * parts)?.enumerate() {
        if !within::<E>(value(a), value(e)) {
            return Err(i);
        }
    }
    Ok(())
}

/// 0・+∞・−∞・NaN・ほかの有限の別。
fn class(value: f64) -> u8 {
    if value == 0.0 {
        0
    } else if value.is_nan() {
        1
    } else if value == f64::INFINITY {
        2
    } else if value == f64::NEG_INFINITY {
        3
    } else {
        4
    }
}

/// 成分ごとの値の別の一致。外れれば最初の成分の番号。
fn judge_class<E: Element>(actual: &[u8], expected: &[u8]) -> Result<(), usize> {
    let size = E::PRECISION.component_bytes() as usize;
    for (i, (a, e)) in components(actual, expected, size)?.enumerate() {
        if class(E::widen(a)) != class(E::widen(e)) {
            return Err(i);
        }
    }
    Ok(())
}

/// 四則と絶対値の出力 1 要素の成分の数。
fn output_parts(op: ComplexOp) -> usize {
    if op == ComplexOp::Abs { 1 } else { 2 }
}

/// 要素ごとに、式で合否を付けるか。
///
/// 外れるのは、入力か参照の出力に無限大・NaN がある要素（あふれを含む）と、
/// 除算で除数が 0 か、式の分母が f32 であふれる要素。
fn formula_mask<E: Element>(op: ComplexOp, a: &[E], b: &[E], expected: &[u8]) -> Vec<bool> {
    let size = E::PRECISION.component_bytes() as usize;
    let finite = |bytes: &[u8]| bytes.chunks(size).all(|c| E::widen(c).is_finite());
    expected
        .chunks(size * output_parts(op))
        .zip(a.iter().zip(b))
        .map(|(out, (&x, &y))| {
            let (x, y) = (complex_bytes(&[x]), complex_bytes(&[y]));
            let valid = finite(out) && finite(&x) && (op == ComplexOp::Abs || finite(&y));
            if op != ComplexOp::Div {
                return valid;
            }
            let (c, d) = (E::widen(&y[..size]) as f32, E::widen(&y[size..]) as f32);
            let denominator = if c.abs() >= d.abs() {
                c + d * (d / c)
            } else {
                c * (c / d) + d
            };
            // 除数が 0 なら分母は NaN。
            valid && denominator.is_finite()
        })
        .collect()
}

/// `formula` が真の要素は式で、偽の要素は成分の値の別で判定する。
///
/// 通れば式の対象外の要素の数、外れれば最初の要素の番号。
fn judge_math<E: Element>(
    actual: &[u8],
    expected: &[u8],
    parts: usize,
    formula: &[bool],
) -> Result<usize, usize> {
    let width = E::PRECISION.component_bytes() as usize * parts;
    for (i, (a, e)) in components(actual, expected, width)?.enumerate() {
        let judged = if formula[i] {
            judge_tolerance::<E>(a, e, parts)
        } else {
            judge_class::<E>(a, e)
        };
        judged.map_err(|_| i)?;
    }
    Ok(formula.iter().filter(|&&inside| !inside).count())
}

/// ビット列で違った要素の数。1 要素の幅は `expected` の長さを `n` で割った値。
fn differing_elements(actual: &[u8], expected: &[u8], n: usize) -> usize {
    let width = expected.len() / n;
    actual
        .chunks(width)
        .zip(expected.chunks(width))
        .filter(|(a, e)| a != e)
        .count()
}

/// `all` のうち `offset` から `len` バイトを返す。その前後が番兵でなければ `None`。
fn guarded_range(all: &[u8], offset: usize, len: usize) -> Option<&[u8]> {
    let end = offset.checked_add(len)?;
    let inside = all.get(offset..end)?;
    let outside = all[..offset].iter().chain(&all[end..]);
    outside.into_iter().all(|&b| b == GUARD).then_some(inside)
}

fn new_device() -> CudaDevice {
    open_device(DeviceRequest {
        backend: BACKEND,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("CUDA device")
}

/// 使う精度の 3 区分の鍵が `S2` 以上でなければ失敗する。
fn require_level<E: Element>(d: &CudaDevice) {
    for class in [
        ComplexClass::Core,
        ComplexClass::Compare,
        ComplexClass::Math,
    ] {
        let feature = complex_feature(class, E::PRECISION);
        let level = d.query(feature);
        assert!(
            matches!(
                level,
                CapabilityLevel::S2
                    | CapabilityLevel::S3
                    | CapabilityLevel::S4
                    | CapabilityLevel::S5
                    | CapabilityLevel::S6
            ),
            "{} is {level:?}",
            feature.0
        );
    }
}

fn all_usage() -> BufferUsage {
    BufferUsage::UPLOAD | BufferUsage::DOWNLOAD | BufferUsage::STORAGE
}

/// 束縛する範囲を途中に持つバッファ。大きさは転送の単位の 4 の倍数で、範囲の前後に余白がある。
struct Region {
    handle: BufferHandle,
    offset: usize,
    len: usize,
}

impl Region {
    /// 全体を番兵で埋め、`element_bytes` の奇数倍の位置に `len` バイトの範囲を取る。
    fn output(d: &CudaDevice, element_bytes: usize, len: usize, usage: BufferUsage) -> Self {
        let offset = OFFSET_ELEMENTS * element_bytes;
        let size = (offset + len + 8).next_multiple_of(4);
        let handle = d.allocate(size as u64, usage).expect("allocate");
        d.upload(&handle, 0, &vec![GUARD; size]).expect("upload");
        Self {
            handle,
            offset,
            len,
        }
    }

    /// 範囲に `bytes` を置く。
    fn input(d: &CudaDevice, element_bytes: usize, bytes: &[u8]) -> Self {
        let region = Self::output(d, element_bytes, bytes.len(), all_usage());
        let mut whole = vec![GUARD; region.handle.size() as usize];
        whole[region.offset..region.offset + region.len].copy_from_slice(bytes);
        d.upload(&region.handle, 0, &whole).expect("upload");
        region
    }

    fn arg(&self) -> ComplexBuffer<'_> {
        ComplexBuffer {
            buffer: &self.handle,
            offset: self.offset as u64,
        }
    }

    fn whole(&self, d: &CudaDevice) -> Vec<u8> {
        d.read("download_blocking", &self.handle, 0, self.handle.size())
            .expect("read")
    }

    /// 範囲を読む。前後の番兵が変わっていれば失敗する。
    fn take(&self, d: &CudaDevice, context: &str) -> Vec<u8> {
        guarded_range(&self.whole(d), self.offset, self.len)
            .unwrap_or_else(|| panic!("{context}: bytes outside the range changed"))
            .to_vec()
    }
}

/// 投入して完了まで待つ。
fn finish(d: &CudaDevice, encoder: CommandEncoder, context: &str) {
    let token = d.submit(encoder, &[]).expect(context);
    d.stream.synchronize().expect(context);
    assert_eq!(d.poll(token), CompletionState::Complete, "{context}");
}

fn records_of(d: &CudaDevice, encoder: &CommandEncoder) -> usize {
    d.open
        .lock()
        .get(&encoder.__backend_id())
        .map_or(0, Vec::len)
}

/// 1 演算を積んで走らせ、出力の範囲を返す。`records` は積まれるはずの記録の数。
fn run(
    d: &CudaDevice,
    op: ComplexOp,
    precision: ComplexPrecision,
    n: usize,
    inputs: &[Vec<u8>],
    output_len: usize,
    records: usize,
) -> Vec<u8> {
    let context = format!("{op:?} {precision:?} n={n}");
    let inputs: Vec<Region> = inputs
        .iter()
        .map(|bytes| Region::input(d, bytes.len() / n, bytes))
        .collect();
    let output = Region::output(d, output_len / n, output_len, all_usage());
    let args: Vec<ComplexBuffer<'_>> = inputs.iter().map(Region::arg).collect();
    let mut encoder = d.create_encoder();
    d.record_complex(&mut encoder, op, precision, n as u64, &args, output.arg())
        .expect(&context);
    assert_eq!(records_of(d, &encoder), records, "{context}");
    finish(d, encoder, &context);
    let got = output.take(d, &context);
    for region in inputs.into_iter().chain([output]) {
        d.free(region.handle);
    }
    got
}

/// `run` の結果を `judge` で照らし、比べた要素・ビット列で違った要素・式の対象外の要素の数を印字する。
///
/// `judge` は通れば式の対象外の要素の数を返す。
fn check<E: Element>(
    d: &CudaDevice,
    op: ComplexOp,
    n: usize,
    a: &[E],
    b: &[E],
    judge: impl Fn(&[u8], &[u8]) -> Result<usize, usize>,
) {
    let precision = E::PRECISION;
    let (inputs, expected) = case(op, a, b);
    let got = run(d, op, precision, n, &inputs, expected.len(), 1);
    let excluded = judge(&got, &expected)
        .unwrap_or_else(|at| panic!("{op:?} {precision:?} n={n}: mismatch at {at}"));
    let differing = differing_elements(&got, &expected, n);
    println!(
        "{op:?} {precision:?} n={n}: compared={n} bit_differences={differing} outside_formula={excluded}"
    );
}

/// 四則か絶対値を走らせ、`formula_mask` の分け方で照らす。
fn check_math<E: Element>(d: &CudaDevice, op: ComplexOp, n: usize, a: &[E], b: &[E]) {
    check(d, op, n, a, b, |got: &[u8], expected: &[u8]| {
        let formula = formula_mask(op, a, b, expected);
        judge_math::<E>(got, expected, output_parts(op), &formula)
    });
}

// device の要らない試験。

fn tolerance_boundary<E: Element>() {
    let one = (1.0, 0.0);
    assert!(within::<E>((1.0 + E::FACTOR, 0.0), one));
    assert!(within::<E>((1.0, E::FACTOR), one));
    assert!(!within::<E>((1.0 + E::FACTOR * 1.001, 0.0), one));
    assert!(!within::<E>((1.0, E::FACTOR * 1.001), one));
    // 差は要素の大きさで見るので、小さいほうの成分が大きくずれても通る。
    assert!(within::<E>((1.0, E::FACTOR / 2.0), (1.0, 0.0)));
    assert!(within::<E>((E::MIN_NORMAL / 2.0, 0.0), (0.0, 0.0)));
    assert!(!within::<E>((E::MIN_NORMAL, 0.0), (0.0, 0.0)));
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(!within::<E>((bad, 0.0), one), "{bad}");
        assert!(!within::<E>((1.0, bad), one), "{bad}");
    }
}

#[test]
fn the_tolerance_accepts_the_boundary_and_rejects_beyond() {
    tolerance_boundary::<Complex32>();
    tolerance_boundary::<ComplexBinary16>();
}

fn judges_reject<E: Element>() {
    let size = E::PRECISION.component_bytes() as usize;
    let of = |re: f32, im: f32| E::from_real_imag(E::from_f32(re), E::from_f32(im));
    let good = complex_bytes(&[of(1.0, 2.0), of(0.0, f32::INFINITY), of(f32::NAN, -3.0)]);
    assert_eq!(judge_bits::<E>(&good, &good), Ok(()));
    assert_eq!(judge_class::<E>(&good, &good), Ok(()));
    let finite = &good[..2 * size];
    assert_eq!(judge_tolerance::<E>(finite, finite, 2), Ok(()));
    assert_eq!(judge_tolerance::<E>(finite, finite, 1), Ok(()));

    let replaced = |at: usize, value: f32| {
        let mut bytes = Vec::new();
        E::push_real(E::from_f32(value), &mut bytes);
        let mut out = good.clone();
        out[at * size..(at + 1) * size].copy_from_slice(&bytes);
        out
    };
    assert_eq!(judge_bits::<E>(&replaced(1, 2.5), &good), Err(1));
    assert_eq!(
        judge_tolerance::<E>(&replaced(1, 2.5)[..2 * size], finite, 2),
        Err(0)
    );
    let swapped = complex_bytes(&[of(2.0, 1.0)]);
    assert_eq!(judge_bits::<E>(&swapped, finite), Err(0));
    assert_eq!(judge_tolerance::<E>(&swapped, finite, 2), Err(0));
    // 成分の別: 0、+∞ と −∞、NaN と有限、有限と 0。
    for (at, value) in [
        (2, 1.0),
        (3, f32::NEG_INFINITY),
        (3, 1.0),
        (4, 1.0),
        (0, 0.0),
        (1, f32::NAN),
    ] {
        assert_eq!(
            judge_class::<E>(&replaced(at, value), &good),
            Err(at),
            "{at} {value}"
        );
    }
    assert!(judge_bits::<E>(&good[size..], &good).is_err());
}

/// `judge_math` が要素ごとに式と値の別を使い分け、外れた要素の番号と対象外の数を返すこと。
fn math_judge_splits<E: Element>() {
    let of = |re: f32, im: f32| E::from_real_imag(E::from_f32(re), E::from_f32(im));
    let formula = [true, false, true, true, false];
    let values = [
        of(1.0, 2.0),
        of(1.0, 2.0),
        of(3.0, 4.0),
        of(1.0, 1.0),
        of(0.0, f32::INFINITY),
    ];
    let expected = complex_bytes(&values);
    let judged = |at: usize, value: E| {
        let mut actual = values;
        actual[at] = value;
        judge_math::<E>(&complex_bytes(&actual), &expected, 2, &formula)
    };
    // 式の外の要素は、値の別が同じなら許容の範囲を超えても通る。
    assert_eq!(judged(1, of(5.0, -7.0)), Ok(2));
    // 式の内の要素は、値の別が同じでも許容の範囲を超えれば外れる。
    assert_eq!(judged(2, of(3.5, 4.0)), Err(2));
    assert_eq!(judged(3, of(1.0, 1.5)), Err(3));
    // 式の外の要素は、虚部の値の別が違えば外れる。返すのは成分でなく要素の番号。
    assert_eq!(judged(4, of(0.0, f32::NEG_INFINITY)), Err(4));

    let reals = |v: [f32; 2]| real_bytes::<E>(&v.map(E::from_f32));
    let magnitude = reals([1.0, 2.0]);
    let judged = |v| judge_math::<E>(&reals(v), &magnitude, 1, &[false, true]);
    assert_eq!(judged([5.0, 2.0]), Ok(1));
    assert_eq!(judged([1.0, 2.5]), Err(1));
}

#[test]
fn the_judges_reject_one_changed_element() {
    judges_reject::<Complex32>();
    judges_reject::<ComplexBinary16>();
    math_judge_splits::<Complex32>();
    math_judge_splits::<ComplexBinary16>();

    let mut all = vec![GUARD; 12];
    all[3..7].copy_from_slice(&[1, 2, 3, 4]);
    assert_eq!(guarded_range(&all, 3, 4), Some(&all[3..7]));
    for at in [0, 2, 7, 11] {
        let mut broken = all.clone();
        broken[at] = 0;
        assert_eq!(guarded_range(&broken, 3, 4), None, "{at}");
    }
}

fn inputs_stay_inside<E: Element>() {
    let n = SIZES[SIZES.len() - 1];
    let (a, b) = (generated::<E>(1, n), generated::<E>(2, n));
    let finite = |bytes: &[u8]| {
        bytes
            .chunks(E::PRECISION.component_bytes() as usize)
            .all(|c| E::widen(c).is_finite())
    };
    for op in MATH_OPS {
        let (inputs, expected) = case(op, &a, &b);
        assert!(inputs.iter().all(|i| finite(i)), "{op:?}");
        assert!(finite(&expected), "{op:?}");
        let formula = formula_mask(op, &a, &b, &expected);
        assert_eq!(formula.len(), n, "{op:?}");
        assert!(formula.iter().all(|&inside| inside), "{op:?}");
    }
    let size = E::PRECISION.component_bytes() as usize;
    let mut branches = [0usize; 2];
    for divisor in complex_bytes(&b).chunks(2 * size) {
        let (c, d) = (E::widen(&divisor[..size]), E::widen(&divisor[size..]));
        assert!(c != 0.0 || d != 0.0);
        branches[usize::from(c.abs() >= d.abs())] += 1;
    }
    assert!(branches.iter().all(|&count| count > 0), "{branches:?}");
}

#[test]
fn generated_inputs_stay_inside_the_formula() {
    inputs_stay_inside::<Complex32>();
    inputs_stay_inside::<ComplexBinary16>();
}

fn formula_exclusions<E: Element>() {
    let of = E::from_real_imag;
    let [zero, _, infinity, _, nan, _, _, max, one] = E::SPECIALS;
    let applies = |op: ComplexOp, x: E, y: E| {
        let (_, expected) = case(op, &[x], &[y]);
        formula_mask(op, &[x], &[y], &expected)[0]
    };
    let (unit, largest) = (of(one, one), of(max, max));
    for op in MATH_OPS {
        assert!(applies(op, unit, unit), "{op:?}");
        assert!(!applies(op, of(infinity, one), unit), "{op:?}");
        assert!(!applies(op, of(one, nan), unit), "{op:?}");
    }
    assert!(!applies(ComplexOp::Div, unit, of(zero, zero)));
    assert!(!applies(ComplexOp::Add, largest, largest));
    assert!(!applies(ComplexOp::Mul, largest, largest));
    assert!(!applies(ComplexOp::Abs, largest, unit));
    assert!(applies(ComplexOp::Sub, largest, largest));
}

#[test]
fn the_formula_excludes_non_finite_zero_divisor_and_overflow() {
    formula_exclusions::<Complex32>();
    formula_exclusions::<ComplexBinary16>();
    // f32 の分母だけがあふれる除算は、参照の出力が有限でも外れる。
    let x = Complex32 { re: 1.0, im: 1.0 };
    let y = Complex32 {
        re: f32::MAX,
        im: f32::MAX,
    };
    let (_, expected) = case(ComplexOp::Div, &[x], &[y]);
    let formula = formula_mask(ComplexOp::Div, &[x], &[y], &expected);
    assert_eq!(formula, [false]);
}

#[test]
fn differences_are_counted_in_elements() {
    let expected = [1, 2, 3, 4, 5, 6, 7, 8];
    let actual = [9, 9, 3, 4, 5, 6, 7, 9];
    assert_eq!(differing_elements(&actual, &expected, 2), 2);
    assert_eq!(differing_elements(&actual, &expected, 4), 2);
    assert_eq!(differing_elements(&expected, &expected, 4), 0);
}

// device の要る試験。

/// 入力を逆順に書き写し、実部を別のバッファへ書くカーネル。
const USER_KERNELS: &str = r#"
extern "C" __global__ void user_complex_f32(const unsigned int* src, unsigned int* dst, unsigned int* re, unsigned int n) {
    unsigned int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i < n) {
        unsigned int j = n - 1u - i;
        dst[2u * j] = src[2u * i];
        dst[2u * j + 1u] = src[2u * i + 1u];
        re[i] = src[2u * i];
    }
}

extern "C" __global__ void user_complex_f16(const unsigned short* src, unsigned short* dst, unsigned short* re, unsigned int n) {
    unsigned int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i < n) {
        unsigned int j = n - 1u - i;
        dst[2u * j] = src[2u * i];
        dst[2u * j + 1u] = src[2u * i + 1u];
        re[i] = src[2u * i];
    }
}
"#;

fn user_kernel<E: Element>(d: &CudaDevice, entry_point: &str, dtypes: (DType, DType), n: usize) {
    let context = format!("user kernel {:?} n={n}", E::PRECISION);
    let values: Vec<E> = special_elements::<E>()
        .into_iter()
        .chain(generated::<E>(1, n))
        .take(n)
        .collect();
    let element = E::PRECISION.element_bytes() as usize;
    let component = E::PRECISION.component_bytes() as usize;
    let shape = [n as u64];
    // 実部の出力（slot 2）は成分の大きさの奇数倍の offset に束縛する。
    let real_alignment = u32::try_from(component).expect("alignment");
    let declared = [
        (0, dtypes.0, &shape[..], 4),
        (1, dtypes.0, &shape[..], 4),
        (2, dtypes.1, &shape[..], real_alignment),
        (3, DType::U32, &[1][..], 4),
    ]
    .map(|(slot, dtype, shape, alignment)| OperandSpec {
        slot,
        dtype,
        shape,
        stride: &[1],
        alignment,
    });
    let pipeline = d
        .create_pipeline_checked(
            PipelineInput::CudaC {
                source: USER_KERNELS,
                entry_point,
            },
            &BindingLayout::new(vec![0, 1, 2, 3]),
            &declared,
        )
        .expect(&context);
    let source = Region::input(d, element, &complex_bytes(&values));
    let reversed = Region::output(d, element, n * element, all_usage());
    let real = Region::output(d, component, n * component, all_usage());
    let count = u32::try_from(n).expect("n").to_le_bytes();
    let mut encoder = d.create_encoder();
    let bindings = [&source, &reversed, &real]
        .iter()
        .zip(0u32..)
        .map(|(r, slot)| Binding::new(slot, &r.handle, r.offset as u64))
        .collect::<Vec<_>>();
    d.dispatch_ex(
        &mut encoder,
        &pipeline,
        &bindings,
        &[ConstantBinding::new(3, &count)],
        [u32::try_from(n.div_ceil(256)).expect("blocks"), 1, 1],
        [256, 1, 1],
        &[],
    )
    .expect(&context);
    finish(d, encoder, &context);
    let expected: Vec<E> = values.iter().rev().copied().collect();
    assert_eq!(
        reversed.take(d, &context),
        complex_bytes(&expected),
        "{context}"
    );
    let parts = reference::real_parts(&values).expect("real");
    assert_eq!(real.take(d, &context), real_bytes::<E>(&parts), "{context}");
    for region in [source, reversed, real] {
        d.free(region.handle);
    }
}

#[test]
#[ignore = "requires a CUDA device"]
fn a_user_kernel_reads_and_writes_declared_complex_values() {
    let d = new_device();
    require_level::<Complex32>(&d);
    require_level::<ComplexBinary16>(&d);
    for n in SIZES {
        user_kernel::<Complex32>(&d, "user_complex_f32", (DType::ComplexF32, DType::F32), n);
        user_kernel::<ComplexBinary16>(&d, "user_complex_f16", (DType::ComplexF16, DType::F16), n);
    }
}

fn parts_and_signs<E: Element>(d: &CudaDevice) {
    require_level::<E>(d);
    let special = special_elements::<E>();
    for n in SIZES {
        let specials: Vec<E> = special.iter().copied().cycle().take(n).collect();
        for values in [specials, generated::<E>(1, n)] {
            for op in PARTS_OPS {
                check(d, op, n, &values, &values, |got: &[u8], expected: &[u8]| {
                    judge_bits::<E>(got, expected).map(|()| 0)
                });
            }
        }
    }
}

#[test]
#[ignore = "requires a CUDA device"]
fn parts_and_sign_operations_match_the_reference_bits() {
    let d = new_device();
    parts_and_signs::<Complex32>(&d);
    parts_and_signs::<ComplexBinary16>(&d);
}

fn comparisons<E: Element>(d: &CudaDevice) {
    require_level::<E>(d);
    let pool = comparison_pool::<E>();
    for n in SIZES {
        let (a, b) = cycled(&pool, n);
        for op in COMPARE_OPS {
            // CPU 参照の出力は 0 か 1 だけなので、一致は出力のバイトが 0 か 1 であることも照らす。
            check(d, op, n, &a, &b, |got: &[u8], expected: &[u8]| {
                match got.iter().zip(expected).position(|(g, e)| g != e) {
                    None if got.len() == expected.len() => Ok(0),
                    at => Err(at.unwrap_or(0)),
                }
            });
        }
    }
}

#[test]
#[ignore = "requires a CUDA device"]
fn comparisons_match_the_reference_truth_values() {
    let d = new_device();
    comparisons::<Complex32>(&d);
    comparisons::<ComplexBinary16>(&d);
}

fn within_the_tolerance<E: Element>(d: &CudaDevice) {
    require_level::<E>(d);
    for n in SIZES {
        let (a, b) = (generated::<E>(1, n), generated::<E>(2, n));
        for op in MATH_OPS {
            check_math(d, op, n, &a, &b);
        }
    }
}

#[test]
#[ignore = "requires a CUDA device"]
fn arithmetic_and_magnitude_stay_within_the_tolerance() {
    let d = new_device();
    within_the_tolerance::<Complex32>(&d);
    within_the_tolerance::<ComplexBinary16>(&d);
}

fn special_values<E: Element>(d: &CudaDevice) {
    require_level::<E>(d);
    let pool = special_pairs::<E>();
    for n in SIZES {
        let (a, b) = cycled(&pool, n);
        for op in MATH_OPS {
            check_math(d, op, n, &a, &b);
        }
    }
}

#[test]
#[ignore = "requires a CUDA device"]
fn arithmetic_on_special_values_follows_the_formula_or_the_class() {
    let d = new_device();
    special_values::<Complex32>(&d);
    special_values::<ComplexBinary16>(&d);
}

fn offset_outputs<E: Element>(d: &CudaDevice) {
    require_level::<E>(d);
    // 出力の 1 要素が、1 バイト・成分 1 つ・複素数 1 つになる演算。
    for n in SIZES {
        let (a, b) = (generated::<E>(1, n), generated::<E>(2, n));
        for op in [ComplexOp::Eq, ComplexOp::Real, ComplexOp::Add] {
            let (inputs, expected) = case(op, &a, &b);
            // 範囲の前後は `run` の中の読み戻しが照らす。ここは範囲の中に結果が書かれたことを照らす。
            let got = run(d, op, E::PRECISION, n, &inputs, expected.len(), 1);
            let judged = match op {
                ComplexOp::Eq => (got == expected).then_some(()).ok_or(0),
                ComplexOp::Real => judge_bits::<E>(&got, &expected),
                _ => judge_tolerance::<E>(&got, &expected, 2),
            };
            assert_eq!(judged, Ok(()), "{op:?} {:?} n={n}", E::PRECISION);
        }
    }
}

#[test]
#[ignore = "requires a CUDA device"]
fn the_bytes_around_an_offset_output_are_unchanged() {
    let d = new_device();
    offset_outputs::<Complex32>(&d);
    offset_outputs::<ComplexBinary16>(&d);
}

fn split_launches<E: Element>(d: &CudaDevice) {
    require_level::<E>(d);
    let n = 2_049;
    let (a, b) = (generated::<E>(1, n), generated::<E>(2, n));
    let (inputs, expected) = case(ComplexOp::Add, &a, &b);
    // 9 block を 3 block ずつ、3 回の起動に分ける。
    let got = run(
        d,
        ComplexOp::Add,
        E::PRECISION,
        n,
        &inputs,
        expected.len(),
        3,
    );
    let judged = judge_tolerance::<E>(&got, &expected, 2);
    assert!(judged.is_ok(), "Add {:?} n={n}: {judged:?}", E::PRECISION);
}

#[test]
#[ignore = "requires a CUDA device"]
fn split_launches_match_the_reference() {
    let mut d = new_device();
    assert!(d.limits.max_dispatch_dims[0] >= 3);
    d.limits.max_dispatch_dims[0] = 3;
    split_launches::<Complex32>(&d);
    split_launches::<ComplexBinary16>(&d);
}

#[test]
#[ignore = "requires a CUDA device"]
fn refused_calls_leave_the_encoder_and_output_unchanged() {
    let d = new_device();
    require_level::<Complex32>(&d);
    let n = 4u64;
    let element = 8;
    let values = complex_bytes(&generated::<Complex32>(1, 4));
    let a = Region::input(&d, element, &values);
    let b = Region::input(&d, element, &values);
    let output = Region::output(&d, element, values.len(), all_usage());
    let no_storage = Region::output(
        &d,
        element,
        values.len(),
        BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
    );
    let regions = [&a, &b, &output, &no_storage];
    let before: Vec<Vec<u8>> = regions.iter().map(|r| r.whole(&d)).collect();
    let shifted = ComplexBuffer {
        buffer: &a.handle,
        offset: a.offset as u64 + 4,
    };
    let past_the_end = ComplexBuffer {
        buffer: &output.handle,
        offset: output.handle.size().next_multiple_of(element as u64),
    };
    let cases: [(&str, u64, Vec<ComplexBuffer<'_>>, ComplexBuffer<'_>); 6] = [
        ("zero elements", 0, vec![a.arg(), b.arg()], output.arg()),
        ("misaligned offset", n, vec![shifted, b.arg()], output.arg()),
        ("out of range", n, vec![a.arg(), b.arg()], past_the_end),
        ("overlapping output", n, vec![a.arg(), b.arg()], a.arg()),
        ("input count", n, vec![a.arg()], output.arg()),
        (
            "output without STORAGE",
            n,
            vec![a.arg(), b.arg()],
            no_storage.arg(),
        ),
    ];
    let mut encoder = d.create_encoder();
    for (name, elements, inputs, out) in cases {
        let refused = d.record_complex(
            &mut encoder,
            ComplexOp::Add,
            ComplexPrecision::F32,
            elements,
            &inputs,
            out,
        );
        assert!(
            matches!(refused, Err(ContractError::InvalidArgument(_))),
            "Add F32 n={elements} {name}: {refused:?}"
        );
        assert_eq!(records_of(&d, &encoder), 0, "Add F32 n={elements} {name}");
    }
    finish(&d, encoder, "Add F32 refused calls");
    for (region, bytes) in regions.iter().zip(&before) {
        assert_eq!(&region.whole(&d), bytes, "Add F32 refused calls");
    }
}
