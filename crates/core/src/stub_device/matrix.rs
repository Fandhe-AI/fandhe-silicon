//! `StubDevice` の行列の操作（TASK-2754 のポインタ）。
//!
//! 記録の時に検査して積み、投入の時に CPU で写す。一時の記憶は記録ごとの表が持ち、
//! 投入を登録した後か、記録を捨てたときに手放す。

use std::collections::HashMap;

use super::{Buffers, StubDevice, check_not_mapped, lock};
use crate::capability::BackendKind;
use crate::error::ContractError;
use crate::execution::CommandEncoder;
use crate::matrix::{
    MatrixCopySide, MatrixDescriptor, MatrixOperand, MatrixOperandSide, MatrixOps, MatrixRegion,
    validate_matrix_copy,
};
use crate::memory::{BufferHandle, BufferUsage, MemoryOps};

/// 記録先 1 つ分の行列の記録。
#[derive(Default)]
pub(super) struct StubMatrixRecording {
    /// 番号は並びの位置。
    temporaries: Vec<BufferHandle>,
    copies: Vec<StubMatrixCopy>,
}

impl StubMatrixRecording {
    /// 写しが参照するバッファが解放も対応付けもされていないことと、写し元に書き込み用のビューを貸したことが無いことを
    /// 照らす。ビューに書いた値は表の中身に入らないので、貸したことがある写し元は読み出しと同じく `Unsupported` にする。
    pub(super) fn check(
        &self,
        buffers: &Buffers,
        backend: BackendKind,
    ) -> Result<(), ContractError> {
        for copy in &self.copies {
            for id in [copy.source.buffer, copy.destination.buffer] {
                if !buffers.map.contains_key(&id) {
                    return Err(ContractError::InvalidArgument(
                        "a copied buffer was freed before submit".to_string(),
                    ));
                }
                check_not_mapped(&buffers.mappings, id)?;
            }
            if buffers.write_lent.contains(&copy.source.buffer) {
                return Err(ContractError::Unsupported {
                    op: "submit",
                    backend,
                });
            }
        }
        Ok(())
    }

    /// 記録した順に写す。`check` を通した後に、同じ表の錠の下で呼ぶ。
    pub(super) fn run(&self, map: &mut HashMap<u64, Vec<u8>>) {
        let mut element = Vec::new();
        for copy in &self.copies {
            for row in 0..copy.rows {
                for column in 0..copy.columns {
                    copy_element(map, copy, row, column, &mut element);
                }
            }
        }
    }

    /// 一時の記憶のハンドルを取り出す。呼び出し元が解放する。
    pub(super) fn take_temporaries(&mut self) -> Vec<BufferHandle> {
        std::mem::take(&mut self.temporaries)
    }
}

/// 記録した写し 1 件。
struct StubMatrixCopy {
    rows: u64,
    columns: u64,
    source: StubMatrixSide,
    destination: StubMatrixSide,
}

#[derive(Clone, Copy)]
struct StubMatrixSide {
    buffer: u64,
    offset_bytes: u64,
    descriptor: MatrixDescriptor,
    matrix_index: u64,
    row_origin: u64,
    column_origin: u64,
    transposed: bool,
}

impl StubMatrixSide {
    /// 検査を通った置き場を、番号で持つ形にする。
    fn new(side: MatrixCopySide<'_>) -> Self {
        Self {
            buffer: side.matrix.buffer.__backend_id(),
            offset_bytes: side.matrix.offset_bytes,
            descriptor: side.matrix.descriptor,
            matrix_index: side.matrix_index,
            row_origin: side.row_origin,
            column_origin: side.column_origin,
            transposed: side.transposed,
        }
    }

    /// 写しの `(row, column)` の要素の、バッファの中の位置。検査を通った引数ではあふれない。
    fn position(&self, row: u64, column: u64) -> Option<usize> {
        let (row, column) = if self.transposed {
            (column, row)
        } else {
            (row, column)
        };
        let d = &self.descriptor;
        let matrix = self.matrix_index.checked_mul(d.matrix_stride_bytes())?;
        let row = self
            .row_origin
            .checked_add(row)?
            .checked_mul(d.row_stride_bytes())?;
        let column = self
            .column_origin
            .checked_add(column)?
            .checked_mul(d.element_type().size_bytes())?;
        let at = self
            .offset_bytes
            .checked_add(matrix)?
            .checked_add(row)?
            .checked_add(column)?;
        usize::try_from(at).ok()
    }
}

/// 1 要素を写す。`element` は読みと書きの間の置き場で、呼び出しの間で使い回す。
fn copy_element(
    map: &mut HashMap<u64, Vec<u8>>,
    copy: &StubMatrixCopy,
    row: u64,
    column: u64,
    element: &mut Vec<u8>,
) {
    let size = copy.source.descriptor.element_type().size_bytes() as usize;
    let read = copy.source.position(row, column).and_then(|at| {
        let data = map.get(&copy.source.buffer)?;
        data.get(at..at.checked_add(size)?)
    });
    let Some(read) = read else { return };
    element.clear();
    element.extend_from_slice(read);
    let written = copy.destination.position(row, column).and_then(|at| {
        let data = map.get_mut(&copy.destination.buffer)?;
        data.get_mut(at..at.checked_add(size)?)
    });
    if let Some(written) = written {
        written.copy_from_slice(element);
    }
}

impl StubDevice {
    /// 記録先がこの device の列で開いていることを照らす。
    fn check_open(&self, encoder: &CommandEncoder) -> Result<u64, ContractError> {
        let id = encoder.__backend_id();
        if !lock(&self.queue.open.ids).contains(&id) {
            return Err(ContractError::InvalidArgument(
                "command encoder is not open on this device".to_string(),
            ));
        }
        Ok(id)
    }

    /// 片側の置き場を、共通の検査の引数にする。
    fn resolve_side<'b>(
        &self,
        recording: u64,
        table: Option<&'b StubMatrixRecording>,
        side: &MatrixOperandSide<'b>,
    ) -> Result<MatrixCopySide<'b>, ContractError> {
        let matrix = match side.matrix {
            MatrixOperand::Region(region) => {
                let mut buffers = lock(&self.memory.buffers);
                self.memory.check(&mut buffers.map, region.buffer)?;
                region
            }
            MatrixOperand::Temporary(temporary) => {
                let buffer = usize::try_from(temporary.__backend_index())
                    .ok()
                    .filter(|_| temporary.__backend_recording() == recording)
                    .and_then(|i| table?.temporaries.get(i))
                    .ok_or_else(|| {
                        ContractError::InvalidArgument(
                            "temporary matrix does not belong to this recording".to_string(),
                        )
                    })?;
                MatrixRegion {
                    buffer,
                    offset_bytes: 0,
                    descriptor: temporary.descriptor(),
                }
            }
        };
        Ok(MatrixCopySide {
            matrix,
            matrix_index: side.matrix_index,
            row_origin: side.row_origin,
            column_origin: side.column_origin,
            transposed: side.transposed,
        })
    }
}

impl MatrixOps for StubDevice {
    fn backend_kind(&self) -> BackendKind {
        self.backend
    }

    fn create_matrix_temporary(
        &self,
        encoder: &mut CommandEncoder,
        byte_len: u64,
    ) -> Result<u64, ContractError> {
        let recording = self.check_open(encoder)?;
        let handle = self
            .memory
            .allocate_transient(byte_len, BufferUsage::STORAGE)?;
        let mut matrices = lock(&self.queue.open.matrices);
        let temporaries = &mut matrices.entry(recording).or_default().temporaries;
        temporaries.push(handle);
        Ok(temporaries.len() as u64 - 1)
    }

    fn record_matrix_copy(
        &self,
        encoder: &mut CommandEncoder,
        rows: u64,
        columns: u64,
        source: MatrixOperandSide<'_>,
        destination: MatrixOperandSide<'_>,
    ) -> Result<(), ContractError> {
        let recording = self.check_open(encoder)?;
        let mut matrices = lock(&self.queue.open.matrices);
        let table = matrices.get(&recording);
        let from = self.resolve_side(recording, table, &source)?;
        let to = self.resolve_side(recording, table, &destination)?;
        validate_matrix_copy(rows, columns, from, to)?;
        let copy = StubMatrixCopy {
            rows,
            columns,
            source: StubMatrixSide::new(from),
            destination: StubMatrixSide::new(to),
        };
        matrices.entry(recording).or_default().copies.push(copy);
        encoder.__backend_record();
        Ok(())
    }
}
