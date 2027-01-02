//! Vulkan の SPIR-V のカーネルで、GEMM→加算→Relu とバッチの積和→部分 Top-k を 1 回の投入で流す device の要る試験と、
//! その純粋な部品（TASK-507 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。このファイルが持つのは、背後実装の選択と、カーネルの語の列の供給と、
//! GEMM と要素ごとの演算の起動の形だけ。確保から解放までは `dispatch_flow`、入力の生成・CPU の参照・バッチの起動の形・
//! 候補の併合・判定は `dispatch_flow_cases` が持つ。行列の積と Relu は、試験のカーネルの行列の積と Relu を使う。
//! device の部分は `device` module にあり、`#[ignore]` 付き。

use crate::dispatch_flow_cases::{CaseError, Launch, to_u32, u32_ne_bytes};

/// 行列の積の組の一辺のスレッド数。
const GEMM_TILE: u32 = 8;
/// 要素ごとの演算の組のスレッド数。
const EW_THREADS: u32 = 64;

/// 束縛 `bindings` 個（slot 0 から）の直後の slot に、`u32` を並べた定数 1 個を置く起動の形。
fn launch(groups: [u32; 3], threads: [u32; 3], bindings: u32, constant: &[u32]) -> Launch {
    Launch {
        threads,
        groups,
        layout: (0..=bindings).collect(),
        constants: vec![(bindings, u32_ne_bytes(constant))],
    }
}

/// GEMM の起動の形。x が列（`n`）、y が行（`m`）。定数は `{ m, k, n }`。
/// カーネルが使う添字の積（`m*k`・`k*n`・`m*n`）も `u32` に収まることを照らす。
fn gemm_launch(m: usize, k: usize, n: usize) -> Result<Launch, CaseError> {
    for p in [m.checked_mul(k), k.checked_mul(n), m.checked_mul(n)] {
        to_u32(p.ok_or(CaseError::SizeOverflow)?)?;
    }
    let (m, k, n) = (to_u32(m)?, to_u32(k)?, to_u32(n)?);
    Ok(launch(
        [n.div_ceil(GEMM_TILE), m.div_ceil(GEMM_TILE), 1],
        [GEMM_TILE, GEMM_TILE, 1],
        3,
        &[m, k, n],
    ))
}

/// 要素ごとの演算の起動の形。定数は要素数。長さ 0 は `LengthMismatch`。
fn elementwise_launch(len: usize, bindings: u32) -> Result<Launch, CaseError> {
    let len = to_u32(len)?;
    if len == 0 {
        return Err(CaseError::LengthMismatch);
    }
    Ok(launch(
        [len.div_ceil(EW_THREADS), 1, 1],
        [EW_THREADS, 1, 1],
        bindings,
        &[len],
    ))
}

/// `len` 要素の演算を、組の数が `max_groups` 以下の切れに分ける。切れごとの（先頭の要素、要素の数）。
///
/// 最後のほかの切れの要素の数は 64 の倍数の `max_groups` 倍なので、束縛の `offset` は 256 バイトの倍数になる
/// （`max_groups` が偶数でなくてもよい）。長さ 0 と上限 0 は `LengthMismatch`。
fn split_elementwise(len: usize, max_groups: u32) -> Result<Vec<(usize, usize)>, CaseError> {
    let part = usize::try_from(max_groups)
        .ok()
        .and_then(|groups| groups.checked_mul(EW_THREADS as usize))
        .ok_or(CaseError::SizeOverflow)?;
    if len == 0 || part == 0 {
        return Err(CaseError::LengthMismatch);
    }
    Ok((0..len)
        .step_by(part)
        .map(|first| (first, part.min(len - first)))
        .collect())
}

#[cfg(test)]
mod pure_tests {
    use super::*;

    #[test]
    fn gemm_launch_covers_columns_and_rows_with_8x8_groups() {
        assert_eq!(
            gemm_launch(37, 53, 41),
            Ok(Launch {
                threads: [8, 8, 1],
                groups: [6, 5, 1],
                layout: vec![0, 1, 2, 3],
                constants: vec![(3, u32_ne_bytes(&[37, 53, 41]))],
            })
        );
        for (edge, groups) in [(512, [64, 64, 1]), (2048, [256, 256, 1])] {
            assert_eq!(gemm_launch(edge, edge, edge).map(|l| l.groups), Ok(groups));
        }
        for (m, k, n) in [(usize::MAX, 1, 1), (65_536, 65_536, 1), (65_536, 1, 65_536)] {
            assert_eq!(gemm_launch(m, k, n), Err(CaseError::SizeOverflow));
        }
    }

    #[test]
    fn elementwise_launch_uses_64_threads_and_rejects_zero() {
        for (bindings, layout) in [(3, vec![0, 1, 2, 3]), (2, vec![0, 1, 2])] {
            assert_eq!(
                elementwise_launch(1517, bindings),
                Ok(Launch {
                    threads: [64, 1, 1],
                    groups: [24, 1, 1],
                    layout,
                    constants: vec![(bindings, u32_ne_bytes(&[1517]))],
                })
            );
        }
        assert_eq!(elementwise_launch(0, 3), Err(CaseError::LengthMismatch));
        assert_eq!(
            elementwise_launch(usize::MAX, 3),
            Err(CaseError::SizeOverflow)
        );
    }

    #[test]
    fn elementwise_parts_cover_every_element_within_the_group_limit() {
        assert_eq!(split_elementwise(1517, 65_535), Ok(vec![(0, 1517)]));
        assert_eq!(
            split_elementwise(4_194_240, 65_535),
            Ok(vec![(0, 4_194_240)])
        );
        assert_eq!(
            split_elementwise(4_194_304, 65_535),
            Ok(vec![(0, 4_194_240), (4_194_240, 64)])
        );
        assert_eq!(
            split_elementwise(4_194_304, 65_536),
            Ok(vec![(0, 4_194_304)])
        );
        assert_eq!(
            split_elementwise(130, 1),
            Ok(vec![(0, 64), (64, 64), (128, 2)])
        );
        // 切れの先頭のバイト数は 256 の倍数。
        for max_groups in [1, 3, 65_535] {
            let parts = split_elementwise(4_194_304, max_groups).expect("parts");
            assert!(parts.iter().all(|&(first, _)| (first * 4) % 256 == 0));
        }
        assert_eq!(split_elementwise(0, 1), Err(CaseError::LengthMismatch));
        assert_eq!(split_elementwise(1, 0), Err(CaseError::LengthMismatch));
    }
}

/// device に投入して待ち、出力を読む部分と、それを使う `#[ignore]` 付きの試験。
mod device {
    use std::sync::mpsc;
    use std::time::Duration;

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::Device;
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::execution::{Binding, BindingLayout, ConstantBinding, PipelineInput};
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
    use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, GemmInputsF32, generate_f32};
    use fandhe_silicon_core::test_frame::{
        Declaration, Label, MachineCombination, RunResult, RunSetting, Subject, Verdict,
        judge_and_export,
    };

    use super::{elementwise_launch, gemm_launch, split_elementwise};
    use crate::backend_vulkan::{
        BATCH_SCORES_WORDS, BATCH_TOPK_WORDS, EW_ADD_WORDS, GEMM_WORDS, RELU_WORDS,
        VulkanDeviceProvider,
    };
    use crate::dispatch_flow::{
        self, RunError, StageKernel, StageLaunch, StagePart, run_gemm_add_relu_parts,
        run_scores_topk,
    };
    use crate::dispatch_flow_cases::{
        BatchInputs, BatchOutputs, CaseError, FlowOutputs, INPUT_SEED, LARGE, Launch, SMALL, Scale,
        TOP_K, addend, batch_verdict, flow_reference, flow_verdict, generate_inputs,
        reference_scores, scores_launch, topk_launch,
    };

    /// 各試験の device の部分（device の作成から最後の比べまで）の上限。入力と CPU の参照はその前に作る。
    const LIMIT: Duration = Duration::from_secs(60);

    /// 書かれていないことを見るために、バッファへ先に置く値。
    const UNWRITTEN: u32 = 0x5555_5555;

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

    fn open_device() -> Result<Box<dyn Device>, RunError> {
        dispatch_flow::open_device::<VulkanDeviceProvider>(BackendKind::Vulkan)
    }

    /// 1 段の SPIR-V の語の列と起動の形を、共通の本体に渡す形にする。入口名はどれも `main`。
    fn stage_kernel<'a>(words: &'a [u32], launch: &'a Launch) -> StageKernel<'a> {
        StageKernel {
            input: PipelineInput::SpirV {
                words,
                entry_point: "main",
            },
            launch: StageLaunch {
                layout: &launch.layout,
                constants: &launch.constants,
                groups: launch.groups,
                threads: launch.threads,
                threadgroup_memory: None,
            },
        }
    }

    /// GEMM→加算→Relu の 3 段を 1 回の投入で流す。確保の前に、第 2 項の長さと起動の形を確かめる。
    ///
    /// 加算と Relu は、組の数が `max_groups` と device の上限の小さい方を超えるときは、束縛の `offset` をずらした
    /// dispatch に分ける。
    fn run_flow(
        device: &dyn Device,
        row: GemmGateRow,
        inputs: &GemmInputsF32,
        second: &[f32],
        max_groups: u32,
    ) -> Result<FlowOutputs, RunError> {
        if Some(second.len()) != row.m().checked_mul(row.n()) {
            return Err(RunError::check("add", CaseError::LengthMismatch));
        }
        let gemm =
            gemm_launch(row.m(), row.k(), row.n()).map_err(|e| RunError::check("gemm", e))?;
        let max_groups = max_groups.min(device.limits().max_dispatch_dims[0]);
        let parts =
            split_elementwise(second.len(), max_groups).map_err(|e| RunError::check("add", e))?;
        let launches = |bindings| {
            parts
                .iter()
                .map(|&(first, len)| Ok((first, elementwise_launch(len, bindings)?)))
                .collect::<Result<Vec<_>, CaseError>>()
        };
        let add = launches(3).map_err(|e| RunError::check("add", e))?;
        let relu = launches(2).map_err(|e| RunError::check("relu", e))?;
        run_gemm_add_relu_parts(
            device,
            stage_kernel(&GEMM_WORDS, &gemm),
            stage_parts(&EW_ADD_WORDS, &add),
            stage_parts(&RELU_WORDS, &relu),
            inputs.a(),
            inputs.b(),
            second,
        )
    }

    /// （先頭の要素、起動の形）の列を、束縛の `offset` を持つ切れにする。
    fn stage_parts<'a>(words: &'a [u32], launches: &'a [(usize, Launch)]) -> Vec<StagePart<'a>> {
        launches
            .iter()
            .map(|(first, launch)| StagePart {
                kernel: stage_kernel(words, launch),
                offset: *first as u64 * 4,
            })
            .collect()
    }

    /// バッチの積和→部分 Top-k の 2 段を 1 回の投入で流す。確保の前に、規模を確かめる。
    fn run_batch(
        device: &dyn Device,
        scale: Scale,
        inputs: &BatchInputs,
    ) -> Result<BatchOutputs, RunError> {
        let scores = scores_launch(scale).map_err(|e| RunError::check("scores", e))?;
        let topk = topk_launch(scale, TOP_K).map_err(|e| RunError::check("topk", e))?;
        let score_len = scale
            .score_len()
            .map_err(|e| RunError::check("scores", e))?;
        let candidate_len = scale
            .candidate_len(TOP_K)
            .map_err(|e| RunError::check("topk", e))?;
        let supply = [
            stage_kernel(&BATCH_SCORES_WORDS, &scores),
            stage_kernel(&BATCH_TOPK_WORDS, &topk),
        ];
        run_scores_topk(
            device,
            supply,
            &inputs.queries,
            &inputs.docs,
            score_len,
            candidate_len,
        )
    }

    fn subject(test_id: &str, behavior: &str, thresholds: &[&str]) -> Subject {
        Subject::from_parts(test_id, &[behavior], thresholds).expect("subject")
    }

    /// 試験の枠で判定して書き出し、OK でなければ失敗にする。
    fn judge(subject: &Subject, body: impl FnOnce() -> Verdict) {
        let declaration =
            Declaration::from_parts(&[MachineCombination::VulkanNodeA], &[]).expect("declaration");
        let setting = RunSetting::from_env();
        let outcome = judge_and_export(subject, &declaration, &setting, |_| {
            RunResult::Verdict(body())
        })
        .expect("export failed");
        assert_eq!(outcome.label(), &Label::Ok);
    }

    /// 1 つの形状の GEMM→加算→Relu を流し、3 段の出力がどれも CPU の参照と T-1 で一致するときだけ `Match`。
    /// 入力と参照は上限の外で作る。加算と Relu の 1 つの dispatch の組の数は `max_groups` までにする。
    fn flow_case(test_id: &'static str, row: GemmGateRow, max_groups: u32) {
        let inputs = generate_f32(row).expect("inputs");
        let second = addend(row.m() * row.n()).expect("addend");
        let expected = flow_reference(inputs.a(), inputs.b(), row.m(), row.k(), row.n(), &second)
            .expect("reference");
        within(move || {
            judge(
                &subject(test_id, "ART-80", &["t-1"]),
                || match open_device()
                    .and_then(|d| run_flow(&*d, row, &inputs, &second, max_groups))
                {
                    Ok(out) => flow_verdict(row.name(), &expected, &out),
                    Err(e) => {
                        println!("{e}");
                        Verdict::Mismatch
                    }
                },
            );
        });
    }

    /// 1 つの規模のバッチの積和→部分 Top-k を流す。得点が CPU の参照と T-1 で一致し、候補の併合がクエリごとに
    /// 同じ GPU の得点の全量からの Top-k とビット同一（T-2）で、全クエリがそろうときだけ `Match`。
    /// 入力と参照は上限の外で作る。
    fn batch_case(test_id: &'static str, scale: Scale) {
        let inputs = generate_inputs(scale, INPUT_SEED).expect("inputs");
        let expected = reference_scores(scale, &inputs).expect("reference scores");
        within(move || {
            judge(
                &subject(test_id, "ART-80", &["t-1", "t-2"]),
                || match open_device().and_then(|d| run_batch(&*d, scale, &inputs)) {
                    Ok(out) => batch_verdict(scale, TOP_K, &expected, &out),
                    Err(e) => {
                        println!("{e}");
                        Verdict::Mismatch
                    }
                },
            );
        });
    }

    // ART-80
    /// 37×41×53 の GEMM→加算→Relu の 3 段が CPU の参照と一致する。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn vulkan_gemm_add_relu_odd_matches_reference() {
        flow_case("vulkan_flow_a_odd", GemmGateRow::Odd37x41x53, u32::MAX);
    }

    // ART-80
    /// 加算と Relu を 2 組ずつの切れに分けても（1961 要素で 16 切れ）、3 段が CPU の参照と一致する。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn vulkan_gemm_add_relu_in_parts_matches_reference() {
        flow_case("vulkan_flow_a_odd_parts", GemmGateRow::Odd37x41x53, 2);
    }

    // ART-80
    /// 512×512×512 の GEMM→加算→Relu の 3 段が CPU の参照と一致する。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn vulkan_gemm_add_relu_sq512_matches_reference() {
        flow_case("vulkan_flow_a_sq512", GemmGateRow::Sq512, u32::MAX);
    }

    // ART-80
    /// 2048×2048×2048 の GEMM→加算→Relu の 3 段が CPU の参照と一致する。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn vulkan_gemm_add_relu_sq2048_matches_reference() {
        flow_case("vulkan_flow_a_sq2048", GemmGateRow::Sq2048, u32::MAX);
    }

    // ART-80
    /// 文書 20000・次元 128・クエリ 64 の得点と部分 Top-k が参照と一致する。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn vulkan_scores_and_topk_small_match_reference() {
        batch_case("vulkan_flow_b_small", SMALL);
    }

    // ART-80
    /// 文書 100000・次元 128・クエリ 64 の得点と部分 Top-k が参照と一致する。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn vulkan_scores_and_topk_large_match_reference() {
        batch_case("vulkan_flow_b_large", LARGE);
    }

    /// `len` 要素の、書かれていないことを見るための値を持つバッファ。
    fn filled(device: &dyn Device, len: usize) -> BufferHandle {
        let bytes: Vec<u8> = std::iter::repeat_n(UNWRITTEN.to_ne_bytes(), len)
            .flatten()
            .collect();
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let buffer = device
            .memory()
            .allocate(bytes.len() as u64, usage)
            .expect("allocate");
        assert_eq!(device.memory().upload(&buffer, 0, &bytes), Ok(()));
        buffer
    }

    /// `words` のカーネルの storage buffer を 1 つずつ 1 要素短くすると、`dispatch_ex` が断ることを照らす。
    ///
    /// `needed` は slot の順の要る要素の数。断った後の記録先を投入して、どのバッファも変わらないことを見る。
    fn assert_short_binding_is_refused(
        device: &dyn Device,
        words: &[u32],
        launch: &Launch,
        needed: &[usize],
    ) {
        let pipeline = device
            .compute()
            .expect("compute")
            .create_pipeline(
                PipelineInput::SpirV {
                    words,
                    entry_point: "main",
                },
                &BindingLayout::new(launch.layout.clone()),
            )
            .expect("create_pipeline");
        let exact: Vec<BufferHandle> = needed.iter().map(|&n| filled(device, n)).collect();
        let short: Vec<BufferHandle> = needed.iter().map(|&n| filled(device, n - 1)).collect();
        let constants: Vec<ConstantBinding<'_>> = launch
            .constants
            .iter()
            .map(|(slot, bytes)| ConstantBinding::new(*slot, bytes))
            .collect();
        let mut encoder = device.queue().create_encoder();
        for (short_slot, &len) in needed.iter().enumerate() {
            let bindings: Vec<Binding<'_>> = (0u32..)
                .zip(&exact)
                .enumerate()
                .map(|(i, (slot, buffer))| {
                    let buffer = if i == short_slot { &short[i] } else { buffer };
                    Binding::new(slot, buffer, 0)
                })
                .collect();
            let refused = device.queue().dispatch_ex(
                &mut encoder,
                &pipeline,
                &bindings,
                &constants,
                launch.groups,
                launch.threads,
                &[],
            );
            assert_eq!(
                refused,
                Err(ContractError::InvalidArgument(format!(
                    "dispatch_ex: binding slot {short_slot} is shorter than the {} bytes the kernel uses",
                    len * 4
                )))
            );
        }
        let token = device.queue().submit(encoder, &[]).expect("submit");
        assert_eq!(device.queue().wait_blocking(token, Some(LIMIT)), Ok(()));
        for buffer in exact.iter().chain(&short) {
            let bytes = device
                .memory()
                .download_blocking(buffer, 0, buffer.size())
                .expect("download_blocking");
            assert!(
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|w| *w == UNWRITTEN.to_ne_bytes())
            );
        }
    }

    /// 足した 3 つのカーネル（加算・得点・候補の部分 Top-k）は、短い束縛を記録の前に断る。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn flow_kernels_refuse_a_short_binding_before_recording() {
        const SCALE: Scale = Scale {
            n_docs: 300,
            dim: 5,
            n_queries: 3,
        };
        within(|| {
            let device = open_device().unwrap_or_else(|e| panic!("{e}"));
            let add = elementwise_launch(1517, 3).expect("launch");
            assert_short_binding_is_refused(&*device, &EW_ADD_WORDS, &add, &[1517; 3]);
            let scores = scores_launch(SCALE).expect("launch");
            assert_short_binding_is_refused(
                &*device,
                &BATCH_SCORES_WORDS,
                &scores,
                &[15, 1500, 900],
            );
            let topk = topk_launch(SCALE, TOP_K).expect("launch");
            assert_short_binding_is_refused(&*device, &BATCH_TOPK_WORDS, &topk, &[900, 7680, 7680]);
        });
    }
}
