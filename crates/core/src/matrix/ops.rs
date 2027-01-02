//! 行列の写しを記録する口と、記録に結び付けた一時の行列・ベクトル（TASK-2754 のポインタ）。
//!
//! 呼び出し元は `Device::matrices` から `MatrixOps` を受け、記録先を `MatrixSection` に貸して使う。
//! 一時の値の記憶は背後実装が記録に結び付けて持つ。一時の値は番号と記述子だけを持ち、
//! バッファのハンドルを持たないので、読み書きと対応付けの口へは渡せない。

use std::cell::RefCell;
use std::marker::PhantomData;

use super::{MatrixDescriptor, MatrixRegion, VectorDescriptor, invalid};
use crate::capability::BackendKind;
use crate::error::ContractError;
use crate::execution::CommandEncoder;

/// 行列の操作を記録先に積む口。背後実装が実装する。
///
/// 操作の method は既定の本体を持ち、上書きしない実装は記録先に何も足さずに `Unsupported` を返す。
///
/// ```
/// use fandhe_silicon_core::capability::BackendKind;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::execution::CommandEncoder;
/// use fandhe_silicon_core::matrix::MatrixOps;
///
/// struct Bare;
/// impl MatrixOps for Bare {
///     fn backend_kind(&self) -> BackendKind {
///         BackendKind::Vulkan
///     }
/// }
///
/// let mut encoder = CommandEncoder::__backend_new(1, None);
/// assert_eq!(
///     Bare.create_matrix_temporary(&mut encoder, 16),
///     Err(ContractError::Unsupported {
///         op: "create_matrix_temporary",
///         backend: BackendKind::Vulkan,
///     })
/// );
/// ```
pub trait MatrixOps {
    /// `Unsupported` に載せる背後実装の種類。
    fn backend_kind(&self) -> BackendKind;

    /// `byte_len` バイトの一時の記憶を `encoder` の記録に結び付けて作り、その記録の中の番号を返す。
    ///
    /// 呼び出し元は [`MatrixSection`]。実装は `MemoryOps::allocate_transient` で確保し、投入を登録した後か、
    /// 記録を投入せずに捨てたとき（投入の失敗を含む）に手放す。番号は記録の中だけで意味を持つ。
    ///
    /// # Errors
    ///
    /// 確保の失敗と上限の超過は `allocate_transient` と同じ値。持たない実装は `Unsupported`。
    fn create_matrix_temporary(
        &self,
        encoder: &mut CommandEncoder,
        byte_len: u64,
    ) -> Result<u64, ContractError> {
        let _ = (encoder, byte_len);
        Err(ContractError::Unsupported {
            op: "create_matrix_temporary",
            backend: self.backend_kind(),
        })
    }

    /// `rows` 行 `columns` 列の写しを `encoder` に積む。投入も待ちもしない。
    ///
    /// 引数の意味と検査は [`validate_matrix_copy`](super::validate_matrix_copy) と同じで、一時の値の側は
    /// その記憶の全体を置き場とする。失敗は記録先と写し先に何も足さない。
    ///
    /// # Errors
    ///
    /// 引数の外れと、別の記録の一時の値は `InvalidArgument`。別の device の払い出したバッファは `DeviceMismatch`。
    /// 持たない実装は `Unsupported`。
    fn record_matrix_copy(
        &self,
        encoder: &mut CommandEncoder,
        rows: u64,
        columns: u64,
        source: MatrixOperandSide<'_>,
        destination: MatrixOperandSide<'_>,
    ) -> Result<(), ContractError> {
        let _ = (encoder, rows, columns, source, destination);
        Err(ContractError::Unsupported {
            op: "record_matrix_copy",
            backend: self.backend_kind(),
        })
    }
}

/// 記録に結び付いた一時の行列。[`MatrixSection::temporary_matrix`] だけが作る。
///
/// 区間を借りるので、区間が終わった後と、記録先を投入した後は使えない。
///
/// 投入の前に使うのは通る（対照）:
///
/// ```
/// use fandhe_silicon_core::device::Device;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::matrix::{MatrixDescriptor, MatrixSection};
///
/// fn run(device: &dyn Device, descriptor: MatrixDescriptor) -> Result<(), ContractError> {
///     let ops = device.matrices().expect("matrix operations");
///     let mut encoder = device.queue().create_encoder();
///     let section = MatrixSection::new(ops, &mut encoder);
///     let temporary = section.temporary_matrix(descriptor)?;
///     assert_eq!(temporary.descriptor(), descriptor);
///     device.queue().submit(encoder, &[])?;
///     Ok(())
/// }
/// ```
///
/// 投入の後に使う形はコンパイルできない:
///
/// ```compile_fail,E0505
/// use fandhe_silicon_core::device::Device;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::matrix::{MatrixDescriptor, MatrixSection};
///
/// fn run(device: &dyn Device, descriptor: MatrixDescriptor) -> Result<(), ContractError> {
///     let ops = device.matrices().expect("matrix operations");
///     let mut encoder = device.queue().create_encoder();
///     let section = MatrixSection::new(ops, &mut encoder);
///     let temporary = section.temporary_matrix(descriptor)?;
///     device.queue().submit(encoder, &[])?;
///     assert_eq!(temporary.descriptor(), descriptor);
///     Ok(())
/// }
/// ```
#[derive(Debug)]
pub struct TemporaryMatrix<'s> {
    recording: u64,
    index: u64,
    descriptor: MatrixDescriptor,
    section: PhantomData<&'s ()>,
}

impl TemporaryMatrix<'_> {
    /// 記述子。
    pub fn descriptor(&self) -> MatrixDescriptor {
        self.descriptor
    }

    /// 背後実装向けの口。作った記録先の識別子。
    #[doc(hidden)]
    pub fn __backend_recording(&self) -> u64 {
        self.recording
    }

    /// 背後実装向けの口。`MatrixOps::create_matrix_temporary` が返した番号。
    #[doc(hidden)]
    pub fn __backend_index(&self) -> u64 {
        self.index
    }
}

/// 記録に結び付いた一時のベクトル。[`MatrixSection::temporary_vector`] だけが作る。
///
/// [`TemporaryMatrix`] と同じく区間を借りる。区間より長くは持てない:
///
/// ```compile_fail,E0505
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::matrix::{MatrixSection, VectorDescriptor};
///
/// fn run(section: MatrixSection<'_>, descriptor: VectorDescriptor) -> Result<(), ContractError> {
///     let temporary = section.temporary_vector(descriptor)?;
///     drop(section);
///     assert_eq!(temporary.descriptor(), descriptor);
///     Ok(())
/// }
/// ```
#[derive(Debug)]
pub struct TemporaryVector<'s> {
    recording: u64,
    index: u64,
    descriptor: VectorDescriptor,
    section: PhantomData<&'s ()>,
}

impl TemporaryVector<'_> {
    /// 記述子。
    pub fn descriptor(&self) -> VectorDescriptor {
        self.descriptor
    }

    /// 背後実装向けの口。作った記録先の識別子。
    #[doc(hidden)]
    pub fn __backend_recording(&self) -> u64 {
        self.recording
    }

    /// 背後実装向けの口。`MatrixOps::create_matrix_temporary` が返した番号。
    #[doc(hidden)]
    pub fn __backend_index(&self) -> u64 {
        self.index
    }
}

/// 写しの片側の置き場。
#[non_exhaustive]
#[derive(Debug, Clone, Copy)]
pub enum MatrixOperand<'a> {
    /// バッファの上の行列の並び。
    Region(MatrixRegion<'a>),
    /// 記録に結び付いた一時の行列。
    Temporary(&'a TemporaryMatrix<'a>),
}

impl MatrixOperand<'_> {
    /// 置き場の記述子。
    pub fn descriptor(&self) -> MatrixDescriptor {
        match self {
            Self::Region(region) => region.descriptor,
            Self::Temporary(temporary) => temporary.descriptor(),
        }
    }
}

/// 写しの片側。欄の意味は [`MatrixCopySide`](super::MatrixCopySide) と同じ。
#[derive(Debug, Clone, Copy)]
pub struct MatrixOperandSide<'a> {
    /// 置き場。
    pub matrix: MatrixOperand<'a>,
    /// 並びの中の行列の番号。
    pub matrix_index: u64,
    /// 起点の行。
    pub row_origin: u64,
    /// 起点の列。
    pub column_origin: u64,
    /// この側を転置して扱う。
    pub transposed: bool,
}

/// 記録先を借りて行列の操作を積む区間。
///
/// 生きている間は記録先を可変で借りるので、投入は区間を使い終えた後になる。
pub struct MatrixSection<'e> {
    ops: &'e dyn MatrixOps,
    recording: u64,
    /// 一時の値が区間を共有で借りたまま、次の操作を積めるようにする。
    encoder: RefCell<&'e mut CommandEncoder>,
}

impl<'e> MatrixSection<'e> {
    /// `ops` は `encoder` を作った device の `Device::matrices` の値を渡す。
    pub fn new(ops: &'e dyn MatrixOps, encoder: &'e mut CommandEncoder) -> Self {
        Self {
            ops,
            recording: encoder.__backend_id(),
            encoder: RefCell::new(encoder),
        }
    }

    /// `descriptor` の大きさの一時の行列を作る。中身は 0。
    ///
    /// # Errors
    ///
    /// [`MatrixOps::create_matrix_temporary`] の値。
    pub fn temporary_matrix<'s>(
        &'s self,
        descriptor: MatrixDescriptor,
    ) -> Result<TemporaryMatrix<'s>, ContractError> {
        Ok(TemporaryMatrix {
            recording: self.recording,
            index: self.temporary(descriptor.byte_len())?,
            descriptor,
            section: PhantomData,
        })
    }

    /// `descriptor` の大きさの一時のベクトルを作る。中身は 0。
    ///
    /// # Errors
    ///
    /// [`MatrixOps::create_matrix_temporary`] の値。
    pub fn temporary_vector<'s>(
        &'s self,
        descriptor: VectorDescriptor,
    ) -> Result<TemporaryVector<'s>, ContractError> {
        Ok(TemporaryVector {
            recording: self.recording,
            index: self.temporary(descriptor.byte_len())?,
            descriptor,
            section: PhantomData,
        })
    }

    /// [`MatrixOps::record_matrix_copy`] を積む。別の記録の一時の値は、口へ渡す前に断る。
    ///
    /// # Errors
    ///
    /// 別の記録の一時の値は `InvalidArgument`。ほかは口の値。
    pub fn copy(
        &self,
        rows: u64,
        columns: u64,
        source: MatrixOperandSide<'_>,
        destination: MatrixOperandSide<'_>,
    ) -> Result<(), ContractError> {
        for side in [&source, &destination] {
            if let MatrixOperand::Temporary(temporary) = side.matrix
                && temporary.recording != self.recording
            {
                return Err(invalid(
                    "temporary matrix belongs to another recording".to_string(),
                ));
            }
        }
        self.ops.record_matrix_copy(
            &mut self.encoder.borrow_mut(),
            rows,
            columns,
            source,
            destination,
        )
    }

    fn temporary(&self, byte_len: u64) -> Result<u64, ContractError> {
        self.ops
            .create_matrix_temporary(&mut self.encoder.borrow_mut(), byte_len)
    }
}

impl std::fmt::Debug for MatrixSection<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MatrixSection")
            .field("recording", &self.recording)
            .finish_non_exhaustive()
    }
}
