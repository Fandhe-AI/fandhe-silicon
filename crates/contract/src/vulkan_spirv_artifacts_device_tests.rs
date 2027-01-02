//! 試験のカーネル 3 つ（行列の積・部分 Top-k・Relu の SPIR-V）を `create_pipeline_checked` で作り、
//! `dispatch_checked` で投入して、CPU の参照とビットで照らす試験（TASK-507 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く（Vulkan の作成と投入の門が単体試験のビルドでだけ開く）。
//! 入力と期待を作る部品は device なしで流れ、device の部分は `device` module にあって ignore 属性付き。

use fandhe_silicon_core::execution::DType;
use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::gemm_inputs::SplitMix64;
use fandhe_silicon_core::parity::topk::{TopKReferenceError, reference_topk_f32};

/// 部分 Top-k と Relu の入力の乱数の種。
const SEED: u64 = 0x0507_0002_0000_0001;

/// 書かれていないことを見るために、出力のバッファへ先に置く値。f32 としては有限の値。
const UNWRITTEN: u32 = 0x5555_5555;

/// 出力のバッファで、カーネルが使う長さの後ろに足す要素の数。
const GUARD: usize = 4;

/// 部分 Top-k の `(n, k)`。`k` が有限の値の数より小さい・`n` と同じ・`n` より大きい形。
const TOPK_CASES: [(usize, usize); 3] = [(1000, 10), (200, 200), (70, 100)];

/// Relu の要素の数。`LocalSize` の 64 で割り切れない値。
const RELU_LEN: usize = 1517;

/// 部分 Top-k の入力。乱数の中に、同じ値・NaN（符号の両方）・±∞・±0 を決まった位置に置く。
fn topk_input(n: usize) -> Vec<f32> {
    let mut rng = SplitMix64::new(SEED);
    (0..n)
        .map(|i| {
            let random = rng.next_signed_unit_f32();
            match i % 12 {
                1 => 0.5,
                2 => f32::NAN,
                3 => f32::INFINITY,
                4 => f32::NEG_INFINITY,
                5 => -0.0,
                6 => 0.0,
                7 => 2.0,
                8 => -f32::NAN,
                _ => random,
            }
        })
        .collect()
}

/// 投入の後の番号と値のバッファの期待（どちらも `k + GUARD` 要素）。参照が返す順位の位置だけが変わる。
fn topk_expected(input: &[f32], k: usize) -> Result<(Vec<u32>, Vec<u32>), TopKReferenceError> {
    let mut indices = vec![UNWRITTEN; k + GUARD];
    let mut values = vec![UNWRITTEN; k + GUARD];
    let entries = reference_topk_f32(input, k)?;
    for ((index, value), entry) in indices.iter_mut().zip(&mut values).zip(&entries) {
        *index = entry.slot();
        *value = entry.score_bits();
    }
    Ok((indices, values))
}

/// Relu の入力。正・負の乱数の中に、±0 と絶対値の大きい値を置く。NaN は置かない（結果の値が決まらない）。
fn relu_input(len: usize) -> Vec<f32> {
    let mut rng = SplitMix64::new(SEED);
    (0..len)
        .map(|i| {
            let random = rng.next_signed_unit_f32();
            match i % 10 {
                1 => 0.0,
                2 => -0.0,
                3 => f32::MAX,
                4 => -f32::MAX,
                5 => 1.0e30,
                6 => -1.0e30,
                _ => random,
            }
        })
        .collect()
}

/// Relu の出力のバッファの期待（`len + GUARD` 要素）。正の値はそのまま、ほかは `+0.0`。
fn relu_expected(input: &[f32]) -> Vec<u32> {
    input
        .iter()
        .map(|&x| if x > 0.0 { x.to_bits() } else { 0 })
        .chain([UNWRITTEN; GUARD])
        .collect()
}

/// 入力が ±0 の位置の出力の `-0.0` を `+0.0` に寄せる。
///
/// SPIR-V の `FMax` は、`-0.0` と `+0.0` のどちらを返すかを決めていない。ほかの位置の値は変えない。
fn settle_zero_signs(input: &[f32], output: &mut [u32]) {
    for (&x, y) in input.iter().zip(output) {
        if x == 0.0 && *y == (-0.0_f32).to_bits() {
            *y = 0;
        }
    }
}

/// 外れた要素の数が 0 で、リトルエンディアンのバイト列の SHA-256 が一致することを照らし、1 行を出す。
fn assert_same_words(tag: &str, expected: &[u32], got: &[u32]) {
    assert_eq!(got.len(), expected.len(), "{tag}");
    let mismatched = expected.iter().zip(got).filter(|(e, g)| e != g).count();
    let digest = |words: &[u32]| {
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        sha256_bytes(&bytes)
    };
    let hex: String = digest(got).iter().map(|b| format!("{b:02x}")).collect();
    println!(
        "{tag} len={} mismatched={mismatched} sha256={hex}",
        got.len()
    );
    assert_eq!(mismatched, 0, "{tag}");
    assert_eq!(digest(got), digest(expected), "{tag}");
}

/// `shape` を隙間なく並べる stride。
fn dense_stride(shape: &[u64]) -> Vec<i64> {
    let mut stride = vec![1_i64; shape.len()];
    for i in (1..shape.len()).rev() {
        stride[i - 1] = stride[i] * i64::try_from(shape[i]).expect("the shape fits in i64");
    }
    stride
}

/// 宣言 1 件の型と形。
#[derive(Debug, Clone)]
struct Declared {
    dtype: DType,
    shape: Vec<u64>,
}

impl Declared {
    fn new(dtype: DType, shape: &[usize]) -> Self {
        Self {
            dtype,
            shape: shape.iter().map(|&d| d as u64).collect(),
        }
    }

    /// 宣言の形が表すバイト数。この試験の型はどれも 4 バイト。
    fn bytes(&self) -> u64 {
        self.shape.iter().product::<u64>() * 4
    }
}

#[cfg(test)]
mod pure_tests {
    use super::*;

    #[test]
    fn the_topk_input_has_ties_non_finite_values_and_both_zeros() {
        for (n, _) in TOPK_CASES {
            let input = topk_input(n);
            assert_eq!(input.len(), n);
            let count = |f: &dyn Fn(f32) -> bool| input.iter().filter(|&&x| f(x)).count();
            assert!(count(&|x| x == 0.5) > 1);
            assert!(count(&|x| x == 2.0) > 1);
            assert!(count(&|x| x.is_nan() && x.is_sign_positive()) > 0);
            assert!(count(&|x| x.is_nan() && x.is_sign_negative()) > 0);
            assert!(count(&|x| x == f32::INFINITY) > 0);
            assert!(count(&|x| x == f32::NEG_INFINITY) > 0);
            assert!(count(&|x| x.to_bits() == 0) > 0);
            assert!(count(&|x| x.to_bits() == (-0.0_f32).to_bits()) > 0);
        }
    }

    #[test]
    fn the_topk_expectation_keeps_the_places_without_a_rank() {
        let input = [1.0, f32::NAN, 3.0, 1.0, f32::INFINITY, -0.0, 0.0];
        let (indices, values) = topk_expected(&input, 7).expect("reference");
        let mut want = vec![2, 0, 3, 6, 5];
        want.resize(7 + GUARD, UNWRITTEN);
        assert_eq!(indices, want);
        assert_eq!(values[4], (-0.0_f32).to_bits());
        assert!(values[5..].iter().all(|&v| v == UNWRITTEN));
        // 有限の値が `k` より少ない形がある。
        let (n, k) = TOPK_CASES[1];
        let (indices, _) = topk_expected(&topk_input(n), k).expect("reference");
        assert_eq!(indices[k - 1], UNWRITTEN);
    }

    #[test]
    fn the_relu_input_and_expectation_cover_signs_zeros_and_large_values() {
        let input = relu_input(RELU_LEN);
        for value in [0.0, -0.0, f32::MAX, -f32::MAX, 1.0e30, -1.0e30_f32] {
            assert!(input.iter().any(|x| x.to_bits() == value.to_bits()));
        }
        assert!(!input.iter().any(|x| x.is_nan()));
        let expected = relu_expected(&[2.0, -2.0, 0.0, -0.0]);
        assert_eq!(expected[..4], [2.0_f32.to_bits(), 0, 0, 0]);
        assert_eq!(expected[4..], [UNWRITTEN; GUARD]);
    }

    #[test]
    fn only_a_negative_zero_from_a_zero_input_is_settled() {
        let minus = (-0.0_f32).to_bits();
        let mut output = [minus, minus, minus, 1, UNWRITTEN];
        settle_zero_signs(&[0.0, -0.0, -1.0, 0.0], &mut output);
        assert_eq!(output, [0, 0, minus, 1, UNWRITTEN]);
    }

    #[test]
    fn declared_shapes_give_dense_strides_and_byte_counts() {
        assert_eq!(dense_stride(&[37, 41]), [41, 1]);
        assert_eq!(dense_stride(&[5]), [1]);
        assert_eq!(Declared::new(DType::F32, &[37, 41]).bytes(), 37 * 41 * 4);
    }
}

/// device に触る部分と、それを使う ignore 属性付きの試験。
mod device {
    use std::sync::mpsc;
    use std::time::Duration;

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::execution::{
        Binding, BindingLayout, CommandEncoder, ConstantBinding, OperandSpec, PipelineHandle,
        PipelineInput,
    };
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
    use fandhe_silicon_core::parity::cpu_reference::reference_gemm_f32;
    use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, generate_f32};

    use super::*;
    use crate::backend_vulkan::{GEMM_WORDS, RELU_WORDS, TOPK_WORDS, VulkanDeviceProvider};

    /// device の部分（device の作成から最後の解放まで。CPU の参照の計算を含む）の上限。
    const LIMIT: Duration = Duration::from_secs(300);

    /// 投入 1 回の待ちの上限。
    const WAIT: Duration = Duration::from_secs(120);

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

    fn open_device() -> Box<dyn Device> {
        match VulkanDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        }) {
            Ok(device) => device,
            Err(error) => panic!("the Vulkan device request failed: {error}"),
        }
    }

    /// カーネル 1 つの語の列・`LocalSize`・宣言。`declared` の添字が slot で、最後が定数の slot。
    struct Kernel {
        words: &'static [u32],
        local_size: [u32; 3],
        declared: Vec<Declared>,
        constants: Vec<u8>,
    }

    impl Kernel {
        fn new(
            words: &'static [u32],
            local_size: [u32; 3],
            buffers: Vec<Declared>,
            constants: &[usize],
        ) -> Self {
            let mut declared = buffers;
            declared.push(Declared::new(DType::U32, &[constants.len()]));
            let constants = constants
                .iter()
                .flat_map(|&v| u32::try_from(v).expect("fits in u32").to_ne_bytes())
                .collect();
            Self {
                words,
                local_size,
                declared,
                constants,
            }
        }

        fn gemm(m: usize, k: usize, n: usize) -> Self {
            Self::new(
                &GEMM_WORDS,
                [8, 8, 1],
                vec![
                    Declared::new(DType::F32, &[m, k]),
                    Declared::new(DType::F32, &[k, n]),
                    Declared::new(DType::F32, &[m, n]),
                ],
                &[m, k, n],
            )
        }

        fn topk(n: usize, k: usize) -> Self {
            Self::new(
                &TOPK_WORDS,
                [64, 1, 1],
                vec![
                    Declared::new(DType::F32, &[n]),
                    Declared::new(DType::U32, &[n.min(k)]),
                    Declared::new(DType::F32, &[n.min(k)]),
                ],
                &[n, k],
            )
        }

        fn relu(len: usize) -> Self {
            Self::new(
                &RELU_WORDS,
                [64, 1, 1],
                vec![
                    Declared::new(DType::F32, &[len]),
                    Declared::new(DType::F32, &[len]),
                ],
                &[len],
            )
        }

        /// 定数の slot。storage buffer の slot の次。
        fn constant_slot(&self) -> u32 {
            u32::try_from(self.declared.len() - 1).expect("fits in u32")
        }

        fn create(&self, device: &dyn Device) -> PipelineHandle {
            let strides: Vec<Vec<i64>> = self
                .declared
                .iter()
                .map(|d| dense_stride(&d.shape))
                .collect();
            let layout = BindingLayout::new((0..=self.constant_slot()).collect());
            device
                .compute()
                .expect("compute")
                .create_pipeline_checked(
                    PipelineInput::SpirV {
                        words: self.words,
                        entry_point: "main",
                    },
                    &layout,
                    &specs(&self.declared, &strides),
                )
                .unwrap_or_else(|error| panic!("create_pipeline_checked: {error}"))
        }

        /// slot の順の `buffers` を束縛して、`declared` の宣言で `dispatch_checked` を 1 回呼ぶ。
        fn dispatch_checked(
            &self,
            device: &dyn Device,
            encoder: &mut CommandEncoder,
            pipeline: &PipelineHandle,
            buffers: &[&BufferHandle],
            declared: &[Declared],
            groups: [u32; 3],
        ) -> Result<(), ContractError> {
            let strides: Vec<Vec<i64>> = declared.iter().map(|d| dense_stride(&d.shape)).collect();
            device.queue().dispatch_checked(
                encoder,
                pipeline,
                &bindings(buffers),
                &[ConstantBinding::new(self.constant_slot(), &self.constants)],
                &specs(declared, &strides),
                groups,
                self.local_size,
                &[],
            )
        }

        /// パイプラインを作り、宣言つきで 1 回投入して完了を待つ。
        fn run(&self, device: &dyn Device, buffers: &[&BufferHandle], groups: [u32; 3]) {
            let pipeline = self.create(device);
            let mut encoder = device.queue().create_encoder();
            let recorded = self.dispatch_checked(
                device,
                &mut encoder,
                &pipeline,
                buffers,
                &self.declared,
                groups,
            );
            assert_eq!(recorded, Ok(()));
            submit_and_wait(device, encoder);
        }
    }

    fn specs<'a>(declared: &'a [Declared], strides: &'a [Vec<i64>]) -> Vec<OperandSpec<'a>> {
        declared
            .iter()
            .zip(strides)
            .enumerate()
            .map(|(slot, (d, stride))| OperandSpec {
                slot: u32::try_from(slot).expect("fits in u32"),
                dtype: d.dtype,
                shape: &d.shape,
                stride,
                alignment: 4,
            })
            .collect()
    }

    fn bindings<'a>(buffers: &[&'a BufferHandle]) -> Vec<Binding<'a>> {
        buffers
            .iter()
            .enumerate()
            .map(|(slot, buffer)| {
                Binding::new(u32::try_from(slot).expect("fits in u32"), buffer, 0)
            })
            .collect()
    }

    fn submit_and_wait(device: &dyn Device, encoder: CommandEncoder) {
        let token = device.queue().submit(encoder, &[]).expect("submit");
        assert_eq!(device.queue().wait_blocking(token, Some(WAIT)), Ok(()));
    }

    /// `words` を置いたバッファを作る。
    fn buffer_of(device: &dyn Device, words: &[u32]) -> BufferHandle {
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_ne_bytes()).collect();
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let buffer = device
            .memory()
            .allocate(bytes.len() as u64, usage)
            .expect("allocate");
        assert_eq!(device.memory().upload(&buffer, 0, &bytes), Ok(()));
        buffer
    }

    fn f32_buffer(device: &dyn Device, values: &[f32]) -> BufferHandle {
        let words: Vec<u32> = values.iter().map(|v| v.to_bits()).collect();
        buffer_of(device, &words)
    }

    fn read(device: &dyn Device, buffer: &BufferHandle) -> Vec<u32> {
        device
            .memory()
            .download_blocking(buffer, 0, buffer.size())
            .expect("download_blocking")
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_ne_bytes(*c))
            .collect()
    }

    fn groups_of(len: usize, local: u32) -> u32 {
        u32::try_from(len).expect("fits in u32").div_ceil(local)
    }

    /// `row` の入力の行列の積を流し、出力の全要素を CPU の参照と照らす。
    fn gemm_case(row: GemmGateRow) {
        let (m, k, n) = (row.m(), row.k(), row.n());
        let inputs = generate_f32(row).expect("inputs");
        let reference = reference_gemm_f32(inputs.a(), inputs.b(), m, k, n).expect("reference");
        let expected: Vec<u32> = reference
            .iter()
            .map(|v| v.to_bits())
            .chain([UNWRITTEN; GUARD])
            .collect();
        let device = open_device();
        let a = f32_buffer(&*device, inputs.a());
        let b = f32_buffer(&*device, inputs.b());
        let c = buffer_of(&*device, &vec![UNWRITTEN; m * n + GUARD]);
        // x は列（`n`）、y は行（`m`）。
        let groups = [groups_of(n, 8), groups_of(m, 8), 1];
        Kernel::gemm(m, k, n).run(&*device, &[&a, &b, &c], groups);
        let tag = format!("vulkan-spirv kernel=gemm m={m} k={k} n={n}");
        assert_same_words(&tag, &expected, &read(&*device, &c));
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn gemm_spirv_matches_the_cpu_reference_for_37x41x53() {
        within(|| gemm_case(GemmGateRow::Odd37x41x53));
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn gemm_spirv_matches_the_cpu_reference_for_512x512x512() {
        within(|| gemm_case(GemmGateRow::Sq512));
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn topk_spirv_matches_the_cpu_reference_and_keeps_unwritten_places() {
        within(|| {
            let device = open_device();
            for (n, k) in TOPK_CASES {
                let input = topk_input(n);
                let (want_indices, want_values) = topk_expected(&input, k).expect("reference");
                let scores = f32_buffer(&*device, &input);
                let indices = buffer_of(&*device, &vec![UNWRITTEN; k + GUARD]);
                let values = buffer_of(&*device, &vec![UNWRITTEN; k + GUARD]);
                let groups = [groups_of(n, 64), 1, 1];
                Kernel::topk(n, k).run(&*device, &[&scores, &indices, &values], groups);
                let tag = format!("vulkan-spirv kernel=topk n={n} k={k}");
                assert_same_words(
                    &format!("{tag} out=indices"),
                    &want_indices,
                    &read(&*device, &indices),
                );
                assert_same_words(
                    &format!("{tag} out=values"),
                    &want_values,
                    &read(&*device, &values),
                );
            }
        });
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn relu_spirv_matches_the_cpu_reference() {
        within(|| {
            let device = open_device();
            let input = relu_input(RELU_LEN);
            let src = f32_buffer(&*device, &input);
            let dst = buffer_of(&*device, &vec![UNWRITTEN; RELU_LEN + GUARD]);
            let groups = [groups_of(RELU_LEN, 64), 1, 1];
            Kernel::relu(RELU_LEN).run(&*device, &[&src, &dst], groups);
            let mut got = read(&*device, &dst);
            settle_zero_signs(&input, &mut got);
            assert_same_words("vulkan-spirv kernel=relu", &relu_expected(&input), &got);
        });
    }

    /// `kernel` の storage buffer を 1 つずつ 1 要素短くし、3 つの口がどれも断ることを照らす。
    ///
    /// 断った後の記録先を投入して、どのバッファの中身も変わらないことを見る。
    fn assert_short_bindings_are_refused(device: &dyn Device, kernel: &Kernel, groups: [u32; 3]) {
        let pipeline = kernel.create(device);
        let (storage, _) = kernel.declared.split_at(kernel.declared.len() - 1);
        let filled = |bytes: u64| {
            let elements = usize::try_from(bytes / 4).expect("fits in usize");
            buffer_of(device, &vec![UNWRITTEN; elements])
        };
        let exact: Vec<BufferHandle> = storage.iter().map(|d| filled(d.bytes())).collect();
        let short: Vec<BufferHandle> = storage.iter().map(|d| filled(d.bytes() - 4)).collect();
        let constants = [ConstantBinding::new(
            kernel.constant_slot(),
            &kernel.constants,
        )];
        let mut encoder = device.queue().create_encoder();
        for (slot, operand) in storage.iter().enumerate() {
            let needed = operand.bytes();
            let buffers: Vec<&BufferHandle> = exact
                .iter()
                .enumerate()
                .map(|(i, buffer)| if i == slot { &short[i] } else { buffer })
                .collect();
            let bound = bindings(&buffers);
            let too_short = Err(ContractError::InvalidArgument(format!(
                "dispatch_ex: binding slot {slot} is shorter than the {needed} bytes the kernel uses"
            )));
            let by_ex = device.queue().dispatch_ex(
                &mut encoder,
                &pipeline,
                &bound,
                &constants,
                groups,
                kernel.local_size,
                &[],
            );
            assert_eq!(by_ex, too_short);
            // 短い束縛に収まる形を宣言して、宣言の照らしを通し、カーネルの要る長さの照らしまで届かせる。
            let mut understated = kernel.declared.clone();
            understated[slot] = Declared {
                dtype: operand.dtype,
                shape: vec![needed / 4 - 1],
            };
            let by_checked = kernel.dispatch_checked(
                device,
                &mut encoder,
                &pipeline,
                &buffers,
                &understated,
                groups,
            );
            assert_eq!(by_checked, too_short);
            // 正しい宣言では、宣言の照らし（C4）が先に断る。
            let honest = kernel.dispatch_checked(
                device,
                &mut encoder,
                &pipeline,
                &buffers,
                &kernel.declared,
                groups,
            );
            assert_eq!(
                honest,
                Err(ContractError::InvalidArgument(format!(
                    "C4: slot {slot}: required bytes ({needed}) exceed remaining buffer capacity ({})",
                    needed - 4
                )))
            );
            // `dispatch` は定数を渡せないので、定数を持つこのカーネルは長さを見る前に断られる。
            let by_dispatch = device
                .queue()
                .dispatch(&mut encoder, &pipeline, &bound, groups);
            assert_eq!(
                by_dispatch,
                Err(ContractError::InvalidArgument(format!(
                    "dispatch_ex: slot {} of the binding layout is not provided",
                    kernel.constant_slot()
                )))
            );
        }
        submit_and_wait(device, encoder);
        for buffer in exact.iter().chain(&short) {
            assert!(read(device, buffer).iter().all(|&w| w == UNWRITTEN));
        }
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn short_bindings_are_refused_before_submission_by_every_dispatch_entry() {
        within(|| {
            let device = open_device();
            let gemm = Kernel::gemm(37, 41, 53);
            assert_short_bindings_are_refused(
                &*device,
                &gemm,
                [groups_of(53, 8), groups_of(37, 8), 1],
            );
            let topk = Kernel::topk(200, 10);
            assert_short_bindings_are_refused(&*device, &topk, [groups_of(200, 64), 1, 1]);
            let relu = Kernel::relu(RELU_LEN);
            assert_short_bindings_are_refused(&*device, &relu, [groups_of(RELU_LEN, 64), 1, 1]);
        });
    }
}
