//! 引数の宣言の照らしを通ったパイプライン・束縛・定数の組の型（TASK-428 のポインタ）。
//!
//! 下-1（`fandhe-silicon-contract`）の背後実装が `__backend_check` で作り、同じ組を dispatch に使う側が読む。
//! 照らしの中身は `dispatch_check` の `validate_dispatch_operands` にあり、ここには持たない。

use super::{
    Binding, ConstantBinding, OperandBinding, OperandConstant, OperandSpec, PipelineHandle,
    validate_dispatch_operands,
};
use crate::error::ContractError;
use std::cell::RefCell;

/// 引数の宣言の照らし（C4〜C8）を通った、パイプライン・束縛・定数の組。
///
/// 3 つとも借用で持つので、この値を後で使う間は、束縛したバッファの `free` も、束縛・定数の書き換えもコンパイルに通らない。
/// 欄は非公開で、作る口は背後実装向けだけ。`Clone` を持たない。
/// 示すのは作った時点の照らしの結果だけで、バッファが後の時点でも有効であることは示さない。
///
/// 値を使い終えた後は、解放も書き換えもできる。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::execution::{
///     Binding, CheckedBindings, ConstantBinding, DType, OperandSpec, PipelineHandle,
/// };
/// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
///
/// fn f(ops: &dyn MemoryOps, pipeline: &PipelineHandle, buffer: BufferHandle) -> Result<(), ContractError> {
///     let declared = [
///         OperandSpec { slot: 0, dtype: DType::F32, shape: &[4], stride: &[1], alignment: 0 },
///         OperandSpec { slot: 1, dtype: DType::U32, shape: &[1], stride: &[1], alignment: 0 },
///     ];
///     let mut bytes = [0u8; 4];
///     let mut bindings = [Binding::new(0, &buffer, 0)];
///     let mut consts = [ConstantBinding::new(1, &bytes)];
///     let checked = CheckedBindings::__backend_check(
///         pipeline, &bindings, &consts, &declared, |b| Ok(b.buffer.size()), 1024,
///     )?;
///     assert_eq!(checked.bindings().len(), 1);
///     bindings[0].offset = 16;
///     consts[0].slot = 2;
///     bytes[0] = 1;
///     ops.free(buffer);
///     Ok(())
/// }
/// ```
///
/// この値を後で使うなら、束縛したバッファは `free` に渡せない（BIND-18）。
///
/// ```compile_fail,E0505
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::execution::{Binding, CheckedBindings, PipelineHandle};
/// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
///
/// fn f(ops: &dyn MemoryOps, pipeline: &PipelineHandle, buffer: BufferHandle) -> Result<(), ContractError> {
///     let bindings = [Binding::new(0, &buffer, 0)];
///     let checked = CheckedBindings::__backend_check(
///         pipeline, &bindings, &[], &[], |b| Ok(b.buffer.size()), 1024,
///     )?;
///     ops.free(buffer);
///     assert_eq!(checked.bindings().len(), 1);
///     Ok(())
/// }
/// ```
///
/// 束縛のスライスは書き換えられない。
///
/// ```compile_fail,E0506
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::execution::{Binding, CheckedBindings, PipelineHandle};
/// use fandhe_silicon_core::memory::BufferHandle;
///
/// fn f(pipeline: &PipelineHandle, buffer: &BufferHandle) -> Result<(), ContractError> {
///     let mut bindings = [Binding::new(0, buffer, 0)];
///     let checked = CheckedBindings::__backend_check(
///         pipeline, &bindings, &[], &[], |b| Ok(b.buffer.size()), 1024,
///     )?;
///     bindings[0].offset = 16;
///     assert_eq!(checked.bindings().len(), 1);
///     Ok(())
/// }
/// ```
///
/// 定数のスライスは書き換えられない。
///
/// ```compile_fail,E0506
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::execution::{CheckedBindings, ConstantBinding, PipelineHandle};
///
/// fn f(pipeline: &PipelineHandle, bytes: &[u8]) -> Result<(), ContractError> {
///     let mut consts = [ConstantBinding::new(1, bytes)];
///     let checked = CheckedBindings::__backend_check(
///         pipeline, &[], &consts, &[], |b| Ok(b.buffer.size()), 1024,
///     )?;
///     consts[0].slot = 2;
///     assert_eq!(checked.constants().len(), 1);
///     Ok(())
/// }
/// ```
///
/// 定数が指すバイト列も書き換えられない。
///
/// ```compile_fail,E0506
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::execution::{CheckedBindings, ConstantBinding, PipelineHandle};
///
/// fn f(pipeline: &PipelineHandle) -> Result<(), ContractError> {
///     let mut bytes = [0u8; 4];
///     let consts = [ConstantBinding::new(1, &bytes)];
///     let checked = CheckedBindings::__backend_check(
///         pipeline, &[], &consts, &[], |b| Ok(b.buffer.size()), 1024,
///     )?;
///     bytes[0] = 1;
///     assert_eq!(checked.constants().len(), 1);
///     Ok(())
/// }
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::execution::{CheckedBindings, PipelineHandle};
///
/// fn f(pipeline: &PipelineHandle) {
///     let _ = CheckedBindings {
///         pipeline,
///         bindings: &[],
///         consts: &[],
///         device_id: 1,
///         max_buffer_bytes: 1024,
///         capacities: Vec::new(),
///     };
/// }
/// ```
///
/// 複製はできない。
///
/// ```compile_fail,E0277
/// use fandhe_silicon_core::execution::CheckedBindings;
/// fn needs_clone<T: Clone>() {}
/// needs_clone::<CheckedBindings<'_>>();
/// ```
pub struct CheckedBindings<'a> {
    pipeline: &'a PipelineHandle,
    bindings: &'a [Binding<'a>],
    consts: &'a [ConstantBinding<'a>],
    device_id: u64,
    max_buffer_bytes: u64,
    /// `bindings` と同じ並びの、作った時点の容量（バイト）。
    capacities: Vec<u64>,
}

impl<'a> CheckedBindings<'a> {
    /// 照らしに渡したパイプライン。
    pub fn pipeline(&self) -> &'a PipelineHandle {
        self.pipeline
    }

    /// 照らしに渡した束縛。並びも同じ。
    pub fn bindings(&self) -> &'a [Binding<'a>] {
        self.bindings
    }

    /// 照らしに渡した定数。並びも同じ。
    pub fn constants(&self) -> &'a [ConstantBinding<'a>] {
        self.consts
    }

    /// 背後実装向けの組み立ての口。`validate_dispatch_operands` で 1 回照らし、通れば値を作る。
    ///
    /// - `binding_capacity`: 束縛のバッファの実際の容量を返す。ハンドルを照らして `Err` を返してよい
    /// - 呼ぶ順: C8・C7 の違反では呼ばない。C4 の段で束縛の並びの順に 1 件 1 回ずつ呼び、違反か `Err` で止まる
    /// - エラー: `binding_capacity` の `Err` は、その束縛の C4 の結果の代わりにそのまま返す。ほかは `validate_dispatch_operands` と同じ
    /// - device の識別子は `pipeline` のもの。束縛のバッファの device とは比べない
    #[doc(hidden)]
    pub fn __backend_check<F>(
        pipeline: &'a PipelineHandle,
        bindings: &'a [Binding<'a>],
        consts: &'a [ConstantBinding<'a>],
        declared: &[OperandSpec<'_>],
        binding_capacity: F,
        max_buffer_bytes: u64,
    ) -> Result<Self, ContractError>
    where
        F: Fn(&Binding<'_>) -> Result<u64, ContractError>,
    {
        let operand_bindings: Vec<OperandBinding> = bindings
            .iter()
            .map(|b| OperandBinding {
                slot: b.slot,
                offset: b.offset,
            })
            .collect();
        let operand_consts: Vec<OperandConstant<'_>> = consts
            .iter()
            .map(|c| OperandConstant {
                slot: c.slot,
                bytes: c.bytes,
            })
            .collect();
        let known: RefCell<Vec<Option<u64>>> = RefCell::new(vec![None; bindings.len()]);
        let lookup_error: RefCell<Option<ContractError>> = RefCell::new(None);
        let result = validate_dispatch_operands(
            declared,
            &operand_bindings,
            &operand_consts,
            |operand| {
                // C7 を通った後なので、同じ `slot` の束縛は 1 件だけ。
                let (index, binding) = bindings
                    .iter()
                    .enumerate()
                    .find(|(_, b)| b.slot == operand.slot)?;
                match binding_capacity(binding) {
                    Ok(capacity) => {
                        if let Some(entry) = known.borrow_mut().get_mut(index) {
                            *entry = Some(capacity);
                        }
                        Some(capacity)
                    }
                    Err(error) => {
                        lookup_error.borrow_mut().get_or_insert(error);
                        // 容量 0 で C4 を落としてここで止め、下で `error` を返す。
                        Some(0)
                    }
                }
            },
            max_buffer_bytes,
        );
        if let Some(error) = lookup_error.into_inner() {
            return Err(error);
        }
        result?;
        // 照らしが容量を引かなかった束縛があれば、ここで引く。
        let capacities = bindings
            .iter()
            .zip(known.into_inner())
            .map(|(binding, known)| known.map_or_else(|| binding_capacity(binding), Ok))
            .collect::<Result<Vec<u64>, ContractError>>()?;
        Ok(Self {
            pipeline,
            bindings,
            consts,
            device_id: pipeline.__backend_device_id(),
            max_buffer_bytes,
            capacities,
        })
    }

    /// 背後実装向けの読み出しの口（作った時点の device の識別子）。
    #[doc(hidden)]
    pub fn __backend_device_id(&self) -> u64 {
        self.device_id
    }

    /// 背後実装向けの読み出しの口（作った時点の上限）。
    #[doc(hidden)]
    pub fn __backend_max_buffer_bytes(&self) -> u64 {
        self.max_buffer_bytes
    }

    /// 背後実装向けの読み出しの口（`bindings` の `index` 番目の、作った時点の容量）。範囲外は `None`。
    #[doc(hidden)]
    pub fn __backend_capacity(&self, index: usize) -> Option<u64> {
        self.capacities.get(index).copied()
    }
}
