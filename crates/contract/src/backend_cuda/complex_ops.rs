//! 複素数の演算を、同梱のカーネルの dispatch として記録先に積む口（TASK-2803）。
//!
//! 入口名の表・起動の分け方・定数の並び・能力の答えは device に触らない関数にし、`CudaDevice` の `ComplexOps` が使う。
//! 積むだけで、投入も待ちもしない。

use std::sync::Arc;

use fandhe_silicon_core::capability::{
    Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::complex::{
    COMPLEX_CAPABILITY_KEYS, ComplexBuffer, ComplexClass, ComplexOp, ComplexOps, ComplexPrecision,
    complex_feature, validate_complex_operands,
};
use fandhe_silicon_core::entry_gate::{OperationEntry, admit_entry};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    Binding, BindingLayout, CommandEncoder, CommandQueue, ConstantBinding, CudaCOptions,
    PipelineHandle, PipelineInput,
};

use super::{BACKEND, CudaDevice, PipelineOrigin, RunKey, pipeline_changed};

/// 24 入口を持つ CUDA C のソース。
const COMPLEX_KERNELS_CU: &str = include_str!("complex_kernels.cu");
/// 1 block の thread 数。CUDA C の `FANDHE_COMPLEX_BLOCK` と同じ。
const COMPLEX_THREADS_PER_BLOCK: u32 = 256;
/// params 定数のバイト数。
const COMPLEX_PARAMS_BYTES: usize = 16;
/// 同梱のカーネルを走らせられるビルドか。投入の門と同じく、単体の試験のビルドだけで真。
pub(super) const COMPLEX_KERNELS_RUNNABLE: bool = cfg!(test);

/// 演算と精度の入口名。f32 と f16 の 12 演算ずつ。ほかは `None`。
fn kernel_entry(op: ComplexOp, precision: ComplexPrecision) -> Option<&'static str> {
    macro_rules! by_precision {
        ($name:literal) => {
            match precision {
                ComplexPrecision::F32 => Some(concat!("fandhe_complex_", $name, "_f32")),
                ComplexPrecision::F16 => Some(concat!("fandhe_complex_", $name, "_f16")),
                _ => None,
            }
        };
    }
    match op {
        ComplexOp::Real => by_precision!("real"),
        ComplexOp::Imag => by_precision!("imag"),
        ComplexOp::FromParts => by_precision!("from_parts"),
        ComplexOp::Eq => by_precision!("eq"),
        ComplexOp::Ne => by_precision!("ne"),
        ComplexOp::Add => by_precision!("add"),
        ComplexOp::Sub => by_precision!("sub"),
        ComplexOp::Mul => by_precision!("mul"),
        ComplexOp::Div => by_precision!("div"),
        ComplexOp::Neg => by_precision!("neg"),
        ComplexOp::Conj => by_precision!("conj"),
        ComplexOp::Abs => by_precision!("abs"),
        _ => None,
    }
}

/// 1 回の dispatch の値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Launch {
    /// この dispatch の先頭の block の番号。
    base_group: u64,
    /// block の数。
    blocks: u32,
}

/// `elements` 要素を、`max_blocks` 個以下の block の dispatch に、番号の順に隙間と重なりなく分ける。
fn launch_plan(elements: u64, max_blocks: u32) -> Result<Vec<Launch>, ContractError> {
    let total = elements.div_ceil(u64::from(COMPLEX_THREADS_PER_BLOCK));
    let max = u64::from(max_blocks.max(1));
    let mut plan = Vec::new();
    let mut base_group = 0u64;
    while base_group < total {
        let blocks = u32::try_from((total - base_group).min(max))
            .map_err(|_| ContractError::InvalidArgument("block count overflows".into()))?;
        plan.push(Launch { base_group, blocks });
        base_group += u64::from(blocks);
    }
    Ok(plan)
}

/// CUDA C の `Params` と同じ配置（`n`・`base_group` の順の u64）のバイト列。
fn params_bytes(n: u64, base_group: u64) -> [u8; COMPLEX_PARAMS_BYTES] {
    let mut out = [0u8; COMPLEX_PARAMS_BYTES];
    out[0..8].copy_from_slice(&n.to_le_bytes());
    out[8..16].copy_from_slice(&base_group.to_le_bytes());
    out
}

/// 複素数の能力の鍵の答え。ほかの鍵は `None`。
///
/// `runnable` が偽ならどの鍵も `S0`。真なら f32 の鍵は `f32_base`、f16 の鍵は `shader_f16` が `S2` 以上で `S2`、
/// ほかはその値のまま。bf16 と f64 の鍵は `S0`。
pub(super) fn complex_query(
    runnable: bool,
    f32_base: CapabilityQuery,
    shader_f16: CapabilityQuery,
    feature: FeatureId,
) -> Option<CapabilityQuery> {
    const S0_QUERY: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::S0,
        unsupported_reason: None,
        evidence: None,
    };
    if !COMPLEX_CAPABILITY_KEYS.contains(&feature) {
        return None;
    }
    let of = |precision| {
        [
            ComplexClass::Core,
            ComplexClass::Compare,
            ComplexClass::Math,
        ]
        .into_iter()
        .any(|class| complex_feature(class, precision) == feature)
    };
    let answer = if !runnable {
        S0_QUERY
    } else if of(ComplexPrecision::F32) {
        f32_base
    } else if !of(ComplexPrecision::F16) {
        S0_QUERY
    } else if matches!(
        shader_f16.level,
        CapabilityLevel::S2
            | CapabilityLevel::S3
            | CapabilityLevel::S4
            | CapabilityLevel::S5
            | CapabilityLevel::S6
    ) {
        CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::RuntimeApi),
        }
    } else {
        shader_f16
    };
    Some(answer)
}

/// `record_complex` の、記録先に触る前の照らし。ロスト、提供しない組、引数、段階の不足の順。
fn admit_complex<C: Capabilities + ?Sized>(
    lost: Result<(), ContractError>,
    caps: &C,
    op: ComplexOp,
    precision: ComplexPrecision,
    elements: u64,
    inputs: &[ComplexBuffer<'_>],
    output: ComplexBuffer<'_>,
) -> Result<(), ContractError> {
    lost?;
    admit_entry(
        None,
        caps,
        BACKEND,
        &OperationEntry {
            op: "record_complex",
            feature: complex_feature(op.class(), precision),
            required: CapabilityLevel::S2,
        },
        || validate_complex_operands(op, precision, elements, inputs, output).map(|()| Vec::new()),
    )
}

impl CudaDevice {
    /// (演算, 精度) のパイプラインを返す。無ければ積和をまとめない指定で作って device の表に置く。
    ///
    /// 作成はロストの通知の callback を呼びうるので、表の錠は持たずに作り、先に置かれた物があればそちらを返す。
    fn complex_pipeline(
        &self,
        op: ComplexOp,
        precision: ComplexPrecision,
        input_count: usize,
    ) -> Result<Arc<PipelineHandle>, ContractError> {
        let key = (op, precision);
        if let Some(found) = self
            .complex_pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&key)
        {
            return Ok(Arc::clone(found));
        }
        let unsupported = || ContractError::Unsupported {
            op: "record_complex",
            backend: BACKEND,
        };
        let entry_point = kernel_entry(op, precision).ok_or_else(unsupported)?;
        // 入力、出力、定数の順の slot。
        let last = u32::try_from(input_count).map_err(|_| unsupported())? + 1;
        let handle = Arc::new(self.create_pipeline_requiring(
            PipelineInput::CudaCWithOptions {
                source: COMPLEX_KERNELS_CU,
                entry_point,
                options: CudaCOptions::new().with_fmad(false),
            },
            &BindingLayout::new((0..=last).collect()),
            &[],
            None,
            PipelineOrigin::Bundled,
            None,
        )?);
        Ok(Arc::clone(
            self.complex_pipelines
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .entry(key)
                .or_insert(handle),
        ))
    }

    /// `staging` に積んだ記録を、1 回で `encoder` の末尾へ移す。失敗は `encoder` を変えない。
    ///
    /// `key` は積み始める前に引いた、`pipeline` の中身の鍵。中身が違っていれば `BackendFailure`。
    fn move_staged(
        &self,
        staging: &CommandEncoder,
        encoder: &mut CommandEncoder,
        pipeline: u64,
        key: RunKey,
    ) -> Result<(), ContractError> {
        // `staging` を閉じる前に、`encoder` が中身を使うことを覚える。
        if !self
            .lock_pipelines()
            .record(encoder.__backend_id(), pipeline, key)
        {
            return Err(pipeline_changed());
        }
        let moved = self
            .open
            .move_records(staging.__backend_id(), encoder.__backend_id())?;
        for _ in 0..moved {
            encoder.__backend_record();
        }
        Ok(())
    }
}

impl ComplexOps for CudaDevice {
    /// 照らす順は、ロスト、提供しない組（`Unsupported`）、引数、段階の不足、記録先。どの失敗も `encoder` に何も積まない。
    ///
    /// 起動が複数になる要素数でも、全部を内部の記録先に積めた後にまとめて移す。束縛の用途と別の device の照らしは
    /// `dispatch_ex` が行う。製品のビルドでは能力が `S0` なので `CapabilityInsufficient`。
    fn record_complex(
        &self,
        encoder: &mut CommandEncoder,
        op: ComplexOp,
        precision: ComplexPrecision,
        elements: u64,
        inputs: &[ComplexBuffer<'_>],
        output: ComplexBuffer<'_>,
    ) -> Result<(), ContractError> {
        let _deliver = self.lost_delivery();
        admit_complex(
            self.check_not_lost(),
            self,
            op,
            precision,
            elements,
            inputs,
            output,
        )?;
        self.ensure_encoder_open(encoder)?;
        let plan = launch_plan(elements, self.limits.max_dispatch_dims[0])?;
        let pipeline = self.complex_pipeline(op, precision, inputs.len())?;
        let id = pipeline.__backend_id();
        let key = self
            .lock_pipelines()
            .current(id)
            .map(|(key, _)| key)
            .ok_or_else(pipeline_changed)?;
        let bindings: Vec<Binding<'_>> = inputs
            .iter()
            .chain(std::iter::once(&output))
            .zip(0u32..)
            .map(|(arg, slot)| Binding::new(slot, arg.buffer, arg.offset))
            .collect();
        let const_slot = u32::try_from(bindings.len())
            .map_err(|_| ContractError::InvalidArgument("too many inputs".into()))?;
        let mut staging = CommandQueue::create_encoder(self);
        for launch in &plan {
            let params = params_bytes(elements, launch.base_group);
            CommandQueue::dispatch_ex(
                self,
                &mut staging,
                &pipeline,
                &bindings,
                &[ConstantBinding::new(const_slot, &params)],
                [launch.blocks, 1, 1],
                [COMPLEX_THREADS_PER_BLOCK, 1, 1],
                &[],
            )?;
        }
        self.move_staged(&staging, encoder, id, key)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        CapabilitySnapshot, OpenEncoders, RecordedBuffer, TransferRecord, cuda_capability_of,
        runtime_decided,
    };
    use super::*;
    use fandhe_silicon_core::capability::LimitsTable;
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

    fn clear(buffer_id: u64) -> TransferRecord {
        TransferRecord::Clear {
            buffer: RecordedBuffer {
                buffer_id,
                generation: 0,
            },
            offset: 0,
            size: 4,
        }
    }

    fn ids(records: &[TransferRecord]) -> Vec<u64> {
        records
            .iter()
            .flat_map(TransferRecord::buffers)
            .map(|b| b.buffer_id)
            .collect()
    }

    #[test]
    fn move_records_appends_in_order_and_changes_nothing_on_refusal() {
        let open = OpenEncoders::default();
        open.open(1);
        open.open(2);
        open.record(1, clear(10)).unwrap();
        open.record(1, clear(11)).unwrap();
        open.record(2, clear(20)).unwrap();
        for (from, to) in [(1, 3), (3, 2), (1, 1), (0, 2)] {
            assert!(matches!(
                open.move_records(from, to),
                Err(ContractError::InvalidArgument(_))
            ));
        }
        assert_eq!(ids(&open.lock()[&1]), [10, 11]);
        assert_eq!(ids(&open.lock()[&2]), [20]);
        assert_eq!(open.move_records(1, 2).unwrap(), 2);
        assert_eq!(ids(&open.lock()[&2]), [20, 10, 11]);
        assert!(open.lock()[&1].is_empty());
    }

    #[test]
    fn params_bytes_follow_the_declared_layout() {
        let bytes = params_bytes(0x0102_0304_0506_0708, 9);
        assert_eq!(bytes[0..8], 0x0102_0304_0506_0708u64.to_le_bytes());
        assert_eq!(bytes[8..16], 9u64.to_le_bytes());
        assert!(COMPLEX_KERNELS_CU.contains(
            "struct Params {\n  unsigned long long n;\n  unsigned long long base_group;\n};"
        ));
    }

    #[test]
    fn launch_plan_covers_the_blocks_without_gaps() {
        let launch = |base_group, blocks| Launch { base_group, blocks };
        assert_eq!(launch_plan(1, 4).unwrap(), [launch(0, 1)]);
        assert_eq!(launch_plan(1024, 4).unwrap(), [launch(0, 4)]);
        assert_eq!(
            launch_plan(2049, 4).unwrap(),
            [launch(0, 4), launch(4, 4), launch(8, 1)]
        );
    }

    #[test]
    fn complex_query_answers_by_precision_and_build() {
        let s0 = CapabilityQuery {
            level: CapabilityLevel::S0,
            unsupported_reason: None,
            evidence: None,
        };
        for &key in COMPLEX_CAPABILITY_KEYS {
            let closed =
                complex_query(false, runtime_decided(true), runtime_decided(true), key).unwrap();
            assert_eq!(closed, s0, "{}", key.0);
            let name = key.0;
            for base in [true, false] {
                for f16 in [true, false] {
                    let open =
                        complex_query(true, runtime_decided(base), runtime_decided(f16), key)
                            .unwrap();
                    let expected = if name.ends_with("_F32") {
                        runtime_decided(base)
                    } else if name.ends_with("_BF16") || name.ends_with("_F64") {
                        s0
                    } else {
                        runtime_decided(f16)
                    };
                    assert_eq!(open, expected, "{name}");
                }
            }
        }
        let other = FeatureId("cap:OTHER");
        assert_eq!(
            complex_query(true, runtime_decided(true), runtime_decided(true), other),
            None
        );
    }

    #[test]
    fn the_device_capability_rules_answer_the_complex_keys() {
        use fandhe_silicon_core::complex::{COMPLEX_CORE_BF16, COMPLEX_MATH_F16, COMPLEX_MATH_F32};
        let level = |compute_capability, key| {
            let snapshot = CapabilitySnapshot {
                compute_capability,
                can_map_host_memory: None,
            };
            cuda_capability_of(&snapshot, key).level
        };
        for key in [COMPLEX_MATH_F32, COMPLEX_MATH_F16] {
            assert_eq!(level((7, 5), key), CapabilityLevel::S2, "{}", key.0);
            assert_eq!(
                level((7, 4), key),
                CapabilityLevel::Unsupported,
                "{}",
                key.0
            );
        }
        assert_eq!(level((7, 5), COMPLEX_CORE_BF16), CapabilityLevel::S0);
    }

    /// `prefix` で始まる 2 つの変換の関数の定義を切り出す。
    fn conversions<'a>(source: &'a str, prefix: &str) -> [&'a str; 2] {
        ["float {}bits16_to_f32(", "unsigned short {}f32_to_bits16("].map(|head| {
            let head = format!("static __device__ {}", head.replace("{}", prefix));
            let start = source.find(&head).expect("the function is defined");
            let end = source[start..].find("\n}\n").expect("the function ends");
            &source[start..start + end]
        })
    }

    #[test]
    fn conversion_functions_match_the_native_kernels_except_the_prefix() {
        let native = include_str!("native_kernels.cu").replace("fandhe_native_", "fandhe_complex_");
        assert_eq!(
            conversions(COMPLEX_KERNELS_CU, "fandhe_complex_"),
            conversions(&native, "fandhe_complex_")
        );
    }

    const OPS: [ComplexOp; 12] = [
        ComplexOp::Real,
        ComplexOp::Imag,
        ComplexOp::FromParts,
        ComplexOp::Eq,
        ComplexOp::Ne,
        ComplexOp::Add,
        ComplexOp::Sub,
        ComplexOp::Mul,
        ComplexOp::Div,
        ComplexOp::Neg,
        ComplexOp::Conj,
        ComplexOp::Abs,
    ];
    const PRECISIONS: [ComplexPrecision; 4] = [
        ComplexPrecision::F16,
        ComplexPrecision::Bf16,
        ComplexPrecision::F32,
        ComplexPrecision::F64,
    ];
    /// 入口の宣言の、名前の直前まで。
    const ENTRY_HEAD: &str = "extern \"C\" __global__ void ";

    /// `from` の最初の 1 か所を置き換える。置き換わらなければ失敗する。
    fn altered(source: &str, from: &str, to: &str) -> String {
        let changed = source.replacen(from, to, 1);
        assert_ne!(changed, source, "{from}");
        changed
    }

    /// ソースの入口の名前と本文（宣言から次の宣言の前まで）。重複も残す。
    fn entries(source: &str) -> Vec<(&str, &str)> {
        source
            .split(ENTRY_HEAD)
            .skip(1)
            .map(|chunk| {
                chunk
                    .split_once('(')
                    .expect("the entry has a parameter list")
            })
            .collect()
    }

    #[derive(Debug, PartialEq, Eq)]
    enum EntryProblem {
        Missing(String),
        Extra(String),
        Duplicated(String),
    }

    fn table_names() -> Vec<&'static str> {
        OPS.iter()
            .flat_map(|&op| {
                [ComplexPrecision::F32, ComplexPrecision::F16]
                    .map(|p| kernel_entry(op, p).expect("the pair has an entry"))
            })
            .collect()
    }

    fn entry_table_problems(source: &str) -> Vec<EntryProblem> {
        let table = table_names();
        let declared: Vec<&str> = entries(source).iter().map(|(name, _)| *name).collect();
        let mut problems = Vec::new();
        for name in &table {
            if !declared.contains(name) {
                problems.push(EntryProblem::Missing((*name).to_string()));
            }
        }
        for (at, name) in declared.iter().enumerate() {
            if declared[..at].contains(name) {
                problems.push(EntryProblem::Duplicated((*name).to_string()));
            } else if !table.contains(name) {
                problems.push(EntryProblem::Extra((*name).to_string()));
            }
        }
        problems
    }

    #[test]
    fn entry_table_and_source_are_one_to_one() {
        let mut names = table_names();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 24);
        for p in PRECISIONS {
            assert_eq!(kernel_entry(ComplexOp::Read, p), None);
            assert_eq!(kernel_entry(ComplexOp::Write, p), None);
        }
        for op in OPS {
            assert_eq!(kernel_entry(op, ComplexPrecision::Bf16), None);
            assert_eq!(kernel_entry(op, ComplexPrecision::F64), None);
        }
        let source = COMPLEX_KERNELS_CU;
        assert_eq!(entry_table_problems(source), []);
        assert_eq!(entries(source).len(), 24);

        let name = "fandhe_complex_add_f32";
        let renamed = altered(source, "fandhe_complex_add_f32(", "fandhe_complex_sum_f32(");
        assert_eq!(
            entry_table_problems(&renamed),
            [
                EntryProblem::Missing(name.to_string()),
                EntryProblem::Extra("fandhe_complex_sum_f32".to_string()),
            ]
        );
        for (added, expected) in [
            (name, EntryProblem::Duplicated(name.to_string())),
            ("other", EntryProblem::Extra("other".to_string())),
        ] {
            let more = format!("{source}\n{ENTRY_HEAD}{added}(Params p) {{}}\n");
            assert_eq!(entry_table_problems(&more), [expected]);
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    enum SourceProblem {
        Forbidden(&'static str),
        BlockSize,
        IndexExpression,
        EntryIndex(String),
        Condition(String),
        OutsideAccess(String),
        Subscript(String, String),
        BarePointer(String, String),
    }

    /// `text` の先頭の `{` に対応する `}` の位置。
    fn closing_brace(text: &str) -> usize {
        let mut depth = 0usize;
        for (at, c) in text.char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return at;
                    }
                }
                _ => {}
            }
        }
        panic!("the braces are balanced");
    }

    /// 入口 `entry` の配列 `array` に許す添字。要素ごとの成分が 1 つの配列は `i`、複素数の配列は実部と虚部。
    /// 表に無い組はどの添字も許さない。
    fn allowed_subscripts(entry: &str, array: &str) -> &'static [&'static str] {
        use ComplexOp as Op;
        const SINGLE: &[&str] = &["i"];
        const PAIR: &[&str] = &["2 * i", "2 * i + 1"];
        let op = OPS.into_iter().find(|&op| {
            [ComplexPrecision::F32, ComplexPrecision::F16]
                .into_iter()
                .any(|p| kernel_entry(op, p) == Some(entry))
        });
        let Some(op) = op else {
            return &[];
        };
        match (op, array) {
            (Op::Real | Op::Imag | Op::Abs | Op::Eq | Op::Ne, "out") => SINGLE,
            (Op::FromParts, "re" | "im") => SINGLE,
            (Op::FromParts, "out") => PAIR,
            (Op::Real | Op::Imag | Op::Abs | Op::Neg | Op::Conj, "a") => PAIR,
            (Op::Neg | Op::Conj, "out") => PAIR,
            (Op::Eq | Op::Ne, "a" | "b") => PAIR,
            (Op::Add | Op::Sub | Op::Mul | Op::Div, "a" | "b" | "out") => PAIR,
            _ => &[],
        }
    }

    /// 引数の後の本文で、添字を付けずに使っているポインタの引数の名前。間接参照とポインタ演算を見つける。
    fn bare_pointers(body: &str) -> Vec<&str> {
        let (params, statements) = body.split_once(") {").expect("the entry has a body");
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        params
            .split(',')
            .filter(|param| param.contains('*'))
            .filter_map(|param| param.split_whitespace().last())
            .filter(|name| {
                statements.match_indices(name).any(|(at, _)| {
                    let rest = &statements[at + name.len()..];
                    !statements[..at].ends_with(word) && !rest.starts_with(|c| word(c) || c == '[')
                })
            })
            .collect()
    }

    /// 字句と、入口ごとの要素数の条件、ポインタの引数の使い方、配列ごとの添字の形を照らす。
    fn source_problems(source: &str) -> Vec<SourceProblem> {
        const CONDITION: &str = "if (i < p.n) {";
        let mut problems: Vec<SourceProblem> = ["#include", "float2", "cuComplex", "fma"]
            .into_iter()
            .filter(|word| source.contains(word))
            .map(SourceProblem::Forbidden)
            .collect();
        let block = format!("#define FANDHE_COMPLEX_BLOCK {COMPLEX_THREADS_PER_BLOCK}u\n");
        if !source.contains(&block) {
            problems.push(SourceProblem::BlockSize);
        }
        if !source
            .contains("return (p.base_group + blockIdx.x) * FANDHE_COMPLEX_BLOCK + threadIdx.x;\n")
        {
            problems.push(SourceProblem::IndexExpression);
        }
        for (name, body) in entries(source) {
            let name = name.to_string();
            if !body.contains("unsigned long long i = fandhe_complex_index(p);\n") {
                problems.push(SourceProblem::EntryIndex(name.clone()));
            }
            for pointer in bare_pointers(body) {
                problems.push(SourceProblem::BarePointer(
                    name.clone(),
                    pointer.to_string(),
                ));
            }
            let parts: Vec<&str> = body.split(CONDITION).collect();
            let [before, _] = parts[..] else {
                problems.push(SourceProblem::Condition(name));
                continue;
            };
            let open = before.len() + CONDITION.len() - 1;
            let close = open + closing_brace(&body[open..]);
            if before.contains('[') || body[close..].contains('[') {
                problems.push(SourceProblem::OutsideAccess(name.clone()));
            }
            let guarded = &body[open..close];
            for (at, _) in guarded.match_indices('[') {
                let head = &guarded[..at];
                let array = head
                    .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .next()
                    .unwrap_or(head);
                let rest = &guarded[at + 1..];
                let index = rest.split(']').next().unwrap_or(rest);
                if !allowed_subscripts(&name, array).contains(&index) {
                    let access = format!("{array}[{index}]");
                    problems.push(SourceProblem::Subscript(name.clone(), access));
                }
            }
        }
        problems
    }

    #[test]
    fn kernel_source_keeps_every_access_inside_the_element_count() {
        let source = COMPLEX_KERNELS_CU;
        assert_eq!(source_problems(source), []);
        for word in ["#include", "float2", "cuComplex", "fma"] {
            let more = format!("{source}\n// {word}\n");
            assert_eq!(source_problems(&more), [SourceProblem::Forbidden(word)]);
        }
        // 最初の入口を 1 か所だけ変える。
        let first = || "fandhe_complex_real_f32".to_string();
        let condition = "if (i < p.n) {";
        for (from, to, expected) in [
            ("BLOCK 256u", "BLOCK 128u", SourceProblem::BlockSize),
            (
                "+ threadIdx.x;",
                "+ threadIdx.y;",
                SourceProblem::IndexExpression,
            ),
            (
                "i = fandhe_complex_index(p);",
                "i = threadIdx.x;",
                SourceProblem::EntryIndex(first()),
            ),
            (
                condition,
                "if (i <= p.n) {",
                SourceProblem::Condition(first()),
            ),
            (condition, "{", SourceProblem::Condition(first())),
            (
                condition,
                "out[0] = a[0];\n  if (i < p.n) {",
                SourceProblem::OutsideAccess(first()),
            ),
            (
                "out[i] = a[2 * i];\n  }",
                "out[i] = a[2 * i];\n  }\n  out[0] = a[0];",
                SourceProblem::OutsideAccess(first()),
            ),
            (
                "out[i] = a[2 * i];",
                "out[i] = a[2 * i + 2];",
                SourceProblem::Subscript(first(), "a[2 * i + 2]".to_string()),
            ),
            // 成分 1 つの配列を複素数の添字で、複素数の配列を `i` で読み書きする。
            (
                "out[i] = a[2 * i];",
                "out[2 * i + 1] = a[2 * i];",
                SourceProblem::Subscript(first(), "out[2 * i + 1]".to_string()),
            ),
            (
                "out[i] = a[2 * i];",
                "out[i] = a[i];",
                SourceProblem::Subscript(first(), "a[i]".to_string()),
            ),
            // 添字を使わない読み書き。
            (
                "out[i] = a[2 * i];\n  }",
                "out[i] = a[2 * i];\n  }\n  *out = 0u;",
                SourceProblem::BarePointer(first(), "out".to_string()),
            ),
            (
                "out[i] = a[2 * i];",
                "out[i] = *(a + 2 * i);",
                SourceProblem::BarePointer(first(), "a".to_string()),
            ),
        ] {
            assert_eq!(source_problems(&altered(source, from, to)), [expected]);
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    enum PlanProblem {
        NotContiguous,
        BlocksOutOfRange,
        Total,
    }

    fn plan_problems(plan: &[Launch], elements: u64, max_blocks: u32) -> Vec<PlanProblem> {
        let mut problems = Vec::new();
        let mut next = 0u64;
        for launch in plan {
            if launch.base_group != next {
                problems.push(PlanProblem::NotContiguous);
            }
            if launch.blocks == 0 || launch.blocks > max_blocks {
                problems.push(PlanProblem::BlocksOutOfRange);
            }
            next = launch.base_group + u64::from(launch.blocks);
        }
        let total: u64 = plan.iter().map(|l| u64::from(l.blocks)).sum();
        if total != elements.div_ceil(u64::from(COMPLEX_THREADS_PER_BLOCK)) {
            problems.push(PlanProblem::Total);
        }
        problems
    }

    #[test]
    fn launch_plan_holds_at_the_boundary_sizes() {
        let threads = u64::from(COMPLEX_THREADS_PER_BLOCK);
        for max in [1, 3, 4, 65_535, u32::MAX] {
            let mut sizes = vec![1, threads - 1, threads, threads + 1];
            // 上限が大きい組は起動の列が短い小さい要素数だけにする。
            if max != u32::MAX {
                let full = threads * u64::from(max);
                sizes.extend([full - 1, full, full + 1]);
            }
            for elements in sizes {
                let plan = launch_plan(elements, max).unwrap();
                assert_eq!(plan_problems(&plan, elements, max), [], "{elements} {max}");
            }
        }

        let (elements, max) = (threads * 10, 4);
        let plan = launch_plan(elements, max).unwrap();
        assert_eq!(plan.len(), 3);
        let check = |change: &dyn Fn(&mut Vec<Launch>), expected: PlanProblem| {
            let mut changed = plan.clone();
            change(&mut changed);
            assert_ne!(changed, plan);
            let problems = plan_problems(&changed, elements, max);
            assert!(problems.contains(&expected), "{changed:?} {problems:?}");
        };
        check(
            &|p| {
                p.remove(1);
            },
            PlanProblem::NotContiguous,
        );
        check(&|p| p[1].base_group -= 1, PlanProblem::NotContiguous);
        check(&|p| p[1].base_group += 1, PlanProblem::NotContiguous);
        check(&|p| p[2].blocks += 1, PlanProblem::Total);
        check(&|p| p[2].blocks -= 1, PlanProblem::Total);
        check(&|p| p[2].blocks = 0, PlanProblem::BlocksOutOfRange);
        check(&|p| p[0].blocks = max + 1, PlanProblem::BlocksOutOfRange);
    }

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    /// `key` だけ `level`、ほかの鍵は `rest` を返す。
    struct Keyed {
        key: FeatureId,
        level: CapabilityLevel,
        rest: CapabilityLevel,
    }

    impl Capabilities for Keyed {
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            if feature == self.key {
                self.level
            } else {
                self.rest
            }
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
    }

    /// compute capability だけを決めた device の能力の規則を返す。
    struct Rules((i32, i32));

    impl Capabilities for Rules {
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            let snapshot = CapabilitySnapshot {
                compute_capability: self.0,
                can_map_host_memory: None,
            };
            cuda_capability_of(&snapshot, feature).level
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
    }

    const ELEMENTS: u64 = 2;

    fn buffer(id: u64, len: u64) -> BufferHandle {
        BufferHandle::__backend_new(0, id, 1, len, BufferUsage::STORAGE)
    }

    fn at(buffer: &BufferHandle, offset: u64) -> ComplexBuffer<'_> {
        ComplexBuffer { buffer, offset }
    }

    /// `ELEMENTS` 要素にちょうど足りる入力と出力。
    fn operands(op: ComplexOp, p: ComplexPrecision) -> (Vec<BufferHandle>, BufferHandle) {
        let (real, complex) = (p.component_bytes(), p.element_bytes());
        let (count, input, output) = match op {
            ComplexOp::Real | ComplexOp::Imag | ComplexOp::Abs => (1, complex, real),
            ComplexOp::FromParts => (2, real, complex),
            ComplexOp::Eq | ComplexOp::Ne => (2, complex, 1),
            ComplexOp::Neg | ComplexOp::Conj => (1, complex, complex),
            _ => (2, complex, complex),
        };
        (
            (0..count).map(|i| buffer(i, ELEMENTS * input)).collect(),
            buffer(9, ELEMENTS * output),
        )
    }

    /// 正しい引数で照らしを呼ぶ。`elements` だけ差し替えられる。
    fn admit_valid(
        lost: Result<(), ContractError>,
        caps: &dyn Capabilities,
        op: ComplexOp,
        p: ComplexPrecision,
        elements: u64,
    ) -> Result<(), ContractError> {
        let (inputs, output) = operands(op, p);
        let inputs: Vec<_> = inputs.iter().map(|b| at(b, 0)).collect();
        admit_complex(lost, caps, op, p, elements, &inputs, at(&output, 0))
    }

    #[test]
    fn admit_complex_refuses_in_order() {
        let lost = ContractError::DeviceLost { generation: 7 };
        let add = ComplexOp::Add;
        let single = ComplexPrecision::F32;
        let old = Rules((7, 4));
        assert_eq!(
            admit_valid(Err(lost.clone()), &old, add, single, 0),
            Err(lost)
        );
        assert_eq!(
            admit_valid(Ok(()), &old, add, single, 0),
            Err(ContractError::Unsupported {
                op: "record_complex",
                backend: BACKEND,
            })
        );
        let new = Rules((7, 5));
        let bf16 = ComplexPrecision::Bf16;
        assert!(matches!(
            admit_valid(Ok(()), &new, add, bf16, 0),
            Err(ContractError::InvalidArgument(_))
        ));
        assert_eq!(
            admit_valid(Ok(()), &new, add, bf16, ELEMENTS),
            Err(ContractError::CapabilityInsufficient {
                feature: complex_feature(add.class(), bf16),
                required: CapabilityLevel::S2,
                actual: CapabilityLevel::S0,
            })
        );
        assert_eq!(admit_valid(Ok(()), &new, add, single, ELEMENTS), Ok(()));
    }

    #[test]
    fn admit_complex_asks_the_key_of_the_class_and_precision() {
        for op in OPS {
            for p in PRECISIONS {
                let key = complex_feature(op.class(), p);
                let only = Keyed {
                    key,
                    level: CapabilityLevel::S2,
                    rest: CapabilityLevel::S0,
                };
                assert_eq!(admit_valid(Ok(()), &only, op, p, ELEMENTS), Ok(()));
                let all_but = Keyed {
                    key,
                    level: CapabilityLevel::S0,
                    rest: CapabilityLevel::S2,
                };
                assert_eq!(
                    admit_valid(Ok(()), &all_but, op, p, ELEMENTS),
                    Err(ContractError::CapabilityInsufficient {
                        feature: key,
                        required: CapabilityLevel::S2,
                        actual: CapabilityLevel::S0,
                    }),
                    "{op:?} {p:?}"
                );
            }
        }
    }

    #[test]
    fn admit_complex_checks_the_operands_it_is_given() {
        let all = Keyed {
            key: complex_feature(ComplexClass::Math, ComplexPrecision::F32),
            level: CapabilityLevel::S2,
            rest: CapabilityLevel::S2,
        };
        // `a` は 4 バイトずらしても 2 要素が範囲に収まる大きさにする。
        let (a, b, out) = (buffer(1, 24), buffer(2, 16), buffer(3, 16));
        let short = buffer(4, 15);
        let call = |op, n, inputs: &[ComplexBuffer<'_>], output| {
            let p = ComplexPrecision::F32;
            admit_complex(Ok(()), &all, op, p, n, inputs, output)
        };
        let add = ComplexOp::Add;
        let good = [at(&a, 0), at(&b, 0)];
        assert_eq!(call(add, 2, &good, at(&out, 0)), Ok(()));
        for refused in [
            call(add, 0, &good, at(&out, 0)),
            call(add, 2, &[at(&a, 4), at(&b, 0)], at(&out, 0)),
            call(add, 2, &[at(&short, 0), at(&b, 0)], at(&out, 0)),
            call(add, 2, &good, at(&a, 0)),
            call(add, 2, &good[..1], at(&out, 0)),
            call(ComplexOp::Read, 2, &good, at(&out, 0)),
        ] {
            assert!(
                matches!(refused, Err(ContractError::InvalidArgument(_))),
                "{refused:?}"
            );
        }
    }

    fn level_query(level: CapabilityLevel) -> CapabilityQuery {
        CapabilityQuery {
            level,
            unsupported_reason: None,
            evidence: None,
        }
    }

    fn complex_answers(
        runnable: bool,
        f32_base: CapabilityQuery,
        shader_f16: CapabilityQuery,
    ) -> Vec<(FeatureId, CapabilityQuery)> {
        COMPLEX_CAPABILITY_KEYS
            .iter()
            .map(|&key| {
                let answer = complex_query(runnable, f32_base, shader_f16, key);
                (key, answer.expect("the key is complex"))
            })
            .collect()
    }

    #[test]
    fn complex_query_follows_every_shader_f16_level() {
        use CapabilityLevel::{S0, S1, S2, S3, S4, S5, S6, Unsupported};
        let classes = [
            ComplexClass::Core,
            ComplexClass::Compare,
            ComplexClass::Math,
        ];
        let f16_keys = classes.map(|c| complex_feature(c, ComplexPrecision::F16));
        for level in [S0, S1, S2, S3, S4, S5, S6, Unsupported] {
            let given = level_query(level);
            let expected = match level {
                S0 | S1 | Unsupported => given,
                _ => runtime_decided(true),
            };
            for key in f16_keys {
                assert_eq!(
                    complex_query(true, runtime_decided(true), given, key),
                    Some(expected),
                    "{level:?} {}",
                    key.0
                );
            }
        }
    }

    #[test]
    fn each_complex_query_input_changes_only_its_own_keys() {
        let yes = runtime_decided(true);
        let base = complex_answers(true, yes, yes);
        let changed = |other: &[(FeatureId, CapabilityQuery)]| -> Vec<&'static str> {
            let mut keys: Vec<&str> = base
                .iter()
                .zip(other)
                .filter(|(a, b)| a != b)
                .map(|(a, _)| a.0.0)
                .collect();
            keys.sort_unstable();
            keys
        };
        let keys = |p| {
            let mut keys = [
                ComplexClass::Core,
                ComplexClass::Compare,
                ComplexClass::Math,
            ]
            .map(|c| complex_feature(c, p).0)
            .to_vec();
            keys.sort_unstable();
            keys
        };
        let (f32_keys, f16_keys) = (keys(ComplexPrecision::F32), keys(ComplexPrecision::F16));

        let closed = complex_answers(false, yes, yes);
        assert!(closed.iter().all(|(_, q)| q.level == CapabilityLevel::S0));
        let mut both = [f32_keys.clone(), f16_keys.clone()].concat();
        both.sort_unstable();
        assert_eq!(changed(&closed), both);
        let no = runtime_decided(false);
        assert_eq!(changed(&complex_answers(true, no, yes)), f32_keys);
        assert_eq!(changed(&complex_answers(true, yes, no)), f16_keys);
    }
}
