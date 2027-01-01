//! 複素数の演算を記録先に積む口、その引数の型と device に触らない検査（TASK-2803）。

use super::ComplexOp;
use crate::error::ContractError;
use crate::execution::CommandEncoder;
use crate::memory::{BufferHandle, same_buffer, validate_buffer_range};

/// 複素数の成分の精度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ComplexPrecision {
    /// binary16。
    F16,
    /// bfloat16。
    Bf16,
    /// 32 bit 浮動小数点。
    F32,
    /// 64 bit 浮動小数点。
    F64,
}

impl ComplexPrecision {
    /// 成分 1 つのバイト数。
    ///
    /// ```
    /// use fandhe_silicon_core::complex::ComplexPrecision;
    /// assert_eq!(ComplexPrecision::Bf16.component_bytes(), 2);
    /// ```
    #[must_use]
    pub const fn component_bytes(self) -> u64 {
        match self {
            Self::F16 | Self::Bf16 => 2,
            Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    /// 複素数 1 要素のバイト数（成分の 2 倍）。
    ///
    /// ```
    /// use fandhe_silicon_core::complex::ComplexPrecision;
    /// assert_eq!(ComplexPrecision::F32.element_bytes(), 8);
    /// ```
    #[must_use]
    pub const fn element_bytes(self) -> u64 {
        self.component_bytes() * 2
    }
}

/// 演算の引数 1 つ。バッファと、その中の始まりの位置。
#[derive(Debug, Clone, Copy)]
pub struct ComplexBuffer<'a> {
    /// 対象のバッファ。
    pub buffer: &'a BufferHandle,
    /// 始まりの位置（バイト）。
    pub offset: u64,
}

/// 演算ごとの引数の形。
struct Layout {
    inputs: usize,
    input_bytes: u64,
    output_bytes: u64,
}

/// この口で受けない演算は `None`。
fn layout(op: ComplexOp, precision: ComplexPrecision) -> Option<Layout> {
    let real = precision.component_bytes();
    let complex = precision.element_bytes();
    let (inputs, input_bytes, output_bytes) = match op {
        ComplexOp::Read | ComplexOp::Write => return None,
        ComplexOp::Real | ComplexOp::Imag | ComplexOp::Abs => (1, complex, real),
        ComplexOp::FromParts => (2, real, complex),
        ComplexOp::Eq | ComplexOp::Ne => (2, complex, 1),
        ComplexOp::Add | ComplexOp::Sub | ComplexOp::Mul | ComplexOp::Div => (2, complex, complex),
        ComplexOp::Neg | ComplexOp::Conj => (1, complex, complex),
    };
    Some(Layout {
        inputs,
        input_bytes,
        output_bytes,
    })
}

fn invalid(msg: &str) -> ContractError {
    ContractError::InvalidArgument(msg.to_string())
}

/// 引数 1 つを照らし、範囲のバイト数を返す。
fn check_operand(
    operand: ComplexBuffer<'_>,
    element_bytes: u64,
    elements: u64,
) -> Result<u64, ContractError> {
    if !operand.offset.is_multiple_of(element_bytes) {
        return Err(invalid("offset is not a multiple of the element size"));
    }
    let len = elements
        .checked_mul(element_bytes)
        .ok_or_else(|| invalid("operand byte size overflows"))?;
    validate_buffer_range(operand.offset, len, operand.buffer.size())?;
    Ok(len)
}

/// 演算の引数を device に触らず検査する。
///
/// `elements` は要素の数。1 要素の大きさは、`Real`・`Imag`・`Abs` の出力と `FromParts` の入力が成分 1 つ、
/// `Eq`・`Ne` の出力が 1 バイト、それ以外の引数が複素数 1 要素。
/// 入力は、`Real`・`Imag`・`Abs`・`Neg`・`Conj` が 1 本、`FromParts`・`Eq`・`Ne`・`Add`・`Sub`・`Mul`・`Div` が 2 本。
///
/// 順は、受けない演算、`elements == 0`、引数ごと（入力を並びの順、次に出力）の offset の倍数・バイト数の
/// あふれ・範囲の超過、出力と同じバッファの入力との範囲の重なり、入力の本数。入力どうしの重なりは通す。
/// バッファの用途と払い出し元の device は照らさない。
///
/// # Errors
///
/// 外れは全て `ContractError::InvalidArgument`。[`ComplexOp::Read`]・[`ComplexOp::Write`] も同じ。
pub fn validate_complex_operands(
    op: ComplexOp,
    precision: ComplexPrecision,
    elements: u64,
    inputs: &[ComplexBuffer<'_>],
    output: ComplexBuffer<'_>,
) -> Result<(), ContractError> {
    let layout = layout(op, precision)
        .ok_or_else(|| invalid("read and write are not recorded through this operation"))?;
    if elements == 0 {
        return Err(invalid("element count must be positive"));
    }
    // 入力の 1 要素の大きさは演算ごとに 1 つなので、長さはどの入力も同じ。
    let mut input_len = 0;
    for input in inputs {
        input_len = check_operand(*input, layout.input_bytes, elements)?;
    }
    let output_len = check_operand(output, layout.output_bytes, elements)?;
    // 終端は上の範囲の検査を通っているので、加算はあふれない。
    let overlaps = |input: &ComplexBuffer<'_>| {
        same_buffer(input.buffer, output.buffer)
            && input.offset < output.offset + output_len
            && output.offset < input.offset + input_len
    };
    if inputs.iter().any(overlaps) {
        return Err(invalid("output range overlaps an input range"));
    }
    if inputs.len() != layout.inputs {
        return Err(invalid("input buffer count does not match the operation"));
    }
    Ok(())
}

/// 複素数の演算を記録先に積む操作の集まり。
pub trait ComplexOps {
    /// 演算を `encoder` に積む。投入も待ちもしない。
    ///
    /// 引数の意味と形は [`validate_complex_operands`] と同じ。能力は
    /// [`complex_feature`](super::complex_feature) の鍵を、演算の [`ComplexClass`](super::ComplexClass) と精度で引いて問う。
    ///
    /// # Errors
    ///
    /// 引数の外れは `InvalidArgument`、提供しない組は `Unsupported`。失敗したら `encoder` に何も足さない。
    fn record_complex(
        &self,
        encoder: &mut CommandEncoder,
        op: ComplexOp,
        precision: ComplexPrecision,
        elements: u64,
        inputs: &[ComplexBuffer<'_>],
        output: ComplexBuffer<'_>,
    ) -> Result<(), ContractError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::BufferUsage;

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

    fn buffer(id: u64, len: u64) -> BufferHandle {
        BufferHandle::__backend_new(1, id, 1, len, BufferUsage::STORAGE)
    }

    fn at(buffer: &BufferHandle, offset: u64) -> ComplexBuffer<'_> {
        ComplexBuffer { buffer, offset }
    }

    /// 入力の本数、入力と出力の 1 要素のバイト数（演算ごとの期待を表とは別に書く）。
    fn expected(op: ComplexOp, p: ComplexPrecision) -> (usize, u64, u64) {
        let c = match p {
            ComplexPrecision::F16 | ComplexPrecision::Bf16 => 2,
            ComplexPrecision::F32 => 4,
            ComplexPrecision::F64 => 8,
        };
        match op {
            ComplexOp::Real | ComplexOp::Imag | ComplexOp::Abs => (1, 2 * c, c),
            ComplexOp::FromParts => (2, c, 2 * c),
            ComplexOp::Eq | ComplexOp::Ne => (2, 2 * c, 1),
            ComplexOp::Neg | ComplexOp::Conj => (1, 2 * c, 2 * c),
            _ => (2, 2 * c, 2 * c),
        }
    }

    fn message(r: Result<(), ContractError>) -> String {
        match r {
            Err(ContractError::InvalidArgument(m)) => m,
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    #[test]
    fn exact_sizes_pass_and_one_byte_short_is_rejected() {
        const N: u64 = 3;
        for op in OPS {
            for p in PRECISIONS {
                let (count, in_bytes, out_bytes) = expected(op, p);
                let ins: Vec<_> = (0..count as u64).map(|i| buffer(i, N * in_bytes)).collect();
                let inputs: Vec<_> = ins.iter().map(|b| at(b, 0)).collect();
                let out = buffer(9, N * out_bytes);
                assert_eq!(
                    validate_complex_operands(op, p, N, &inputs, at(&out, 0)),
                    Ok(()),
                    "{op:?} {p:?}"
                );
                let short = buffer(8, N * out_bytes - 1);
                message(validate_complex_operands(op, p, N, &inputs, at(&short, 0)));
                for i in 0..count {
                    let short = buffer(7, N * in_bytes - 1);
                    let mut bad = inputs.clone();
                    bad[i] = at(&short, 0);
                    message(validate_complex_operands(op, p, N, &bad, at(&out, 0)));
                }
            }
        }
    }

    #[test]
    fn zero_count_misalignment_and_overflow_are_rejected() {
        let (a, b, out) = (buffer(1, 64), buffer(2, 64), buffer(3, 64));
        let add = |n, x, y, o| {
            validate_complex_operands(ComplexOp::Add, ComplexPrecision::F32, n, &[x, y], o)
        };
        let ok = (at(&a, 0), at(&b, 0), at(&out, 0));
        assert_eq!(add(2, ok.0, ok.1, ok.2), Ok(()));
        message(add(0, ok.0, ok.1, ok.2));
        // 4 は成分には揃うが、複素数の要素には揃わない。
        message(add(2, at(&a, 4), ok.1, ok.2));
        message(add(2, ok.0, at(&b, 4), ok.2));
        message(add(2, ok.0, ok.1, at(&out, 4)));
        message(add(u64::MAX, ok.0, ok.1, ok.2));
        message(add(2, at(&a, u64::MAX - 7), ok.1, ok.2));
        message(add(2, ok.0, ok.1, at(&out, 56)));
    }

    #[test]
    fn output_must_not_overlap_an_input_of_the_same_buffer() {
        let (shared, other) = (buffer(1, 64), buffer(2, 64));
        let neg =
            |i, o| validate_complex_operands(ComplexOp::Neg, ComplexPrecision::F32, 2, &[i], o);
        // 全部、一部、1 要素の重なり（前後どちらからも）。
        message(neg(at(&shared, 0), at(&shared, 0)));
        message(neg(at(&shared, 0), at(&shared, 8)));
        message(neg(at(&shared, 8), at(&shared, 0)));
        // 隣り合う範囲と、別のバッファは通る。
        assert_eq!(neg(at(&shared, 0), at(&shared, 16)), Ok(()));
        assert_eq!(neg(at(&shared, 16), at(&shared, 0)), Ok(()));
        assert_eq!(neg(at(&shared, 0), at(&other, 0)), Ok(()));
        // 出力の要素が小さい演算でも、範囲はそれぞれの大きさで照らす。
        let real = |o| {
            validate_complex_operands(
                ComplexOp::Real,
                ComplexPrecision::F32,
                2,
                &[at(&shared, 0)],
                at(&shared, o),
            )
        };
        message(real(12));
        assert_eq!(real(16), Ok(()));
        // 入力どうしの重なりは通る。
        assert_eq!(
            validate_complex_operands(
                ComplexOp::Add,
                ComplexPrecision::F32,
                2,
                &[at(&shared, 0), at(&shared, 0)],
                at(&other, 0),
            ),
            Ok(())
        );
    }

    #[test]
    fn input_count_and_unrecorded_operations_are_rejected() {
        let (a, out) = (buffer(1, 64), buffer(2, 64));
        let call = |op, count| {
            let inputs = vec![at(&a, 0); count];
            validate_complex_operands(op, ComplexPrecision::F32, 2, &inputs, at(&out, 0))
        };
        for count in [0, 1, 3] {
            message(call(ComplexOp::Add, count));
        }
        for count in [0, 2] {
            message(call(ComplexOp::Neg, count));
        }
        // 入力が無く、要素数が入力の長さの計算であふれる値でも、本数の誤りを返す。
        let big = buffer(3, u64::MAX);
        let none = validate_complex_operands(
            ComplexOp::Eq,
            ComplexPrecision::F32,
            u64::MAX / 2,
            &[],
            at(&big, 0),
        );
        assert!(message(none).contains("count"));
        for count in [0, 1, 2] {
            message(call(ComplexOp::Read, count));
            message(call(ComplexOp::Write, count));
        }
    }

    #[test]
    fn checks_are_applied_in_a_fixed_order() {
        let (shared, out) = (buffer(1, 64), buffer(2, 64));
        let run = |op, n, i: ComplexBuffer<'_>, o| {
            message(validate_complex_operands(
                op,
                ComplexPrecision::F32,
                n,
                &[i],
                o,
            ))
        };
        let bad = at(&shared, 4);
        assert!(run(ComplexOp::Read, 0, bad, bad).contains("read and write"));
        assert!(run(ComplexOp::Add, 0, bad, bad).contains("element count"));
        assert!(run(ComplexOp::Add, u64::MAX, bad, bad).contains("multiple"));
        assert!(run(ComplexOp::Add, u64::MAX, at(&shared, 0), bad).contains("overflows"));
        assert!(run(ComplexOp::Add, 100, at(&shared, 0), bad).contains("exceeds"));
        assert!(run(ComplexOp::Add, 2, at(&shared, 0), bad).contains("multiple"));
        assert!(run(ComplexOp::Add, 2, at(&shared, 0), at(&shared, 0)).contains("overlaps"));
        assert!(run(ComplexOp::Add, 2, at(&shared, 0), at(&out, 0)).contains("count"));
    }
}
