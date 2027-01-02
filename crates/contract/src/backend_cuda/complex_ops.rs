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
}
