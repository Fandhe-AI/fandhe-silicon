//! ホストから見たメモリレイアウトの組み立てと、アドレス空間への照らし（TASK-1625）。feature `wgsl` の裏。
//!
//! 型の木は作らず、数値型・ベクトル・行列・配列・構造体の順に整列と大きさを下から組み立てる。
//! 純粋関数で、状態・能力・背後実装に触れず、panic しない。拒否は位置の前置きを持たない。

use super::acceptance::{AccessMode, AddressSpace, Rule, WgslScalar, rule_violation};
use crate::error::ContractError;

/// 大きさ・offset・stride の上限（`i32::MAX`）。
const MAX_BYTES: u32 = i32::MAX as u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Scalar,
    Vector,
    Matrix,
    Array,
    Struct,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Self::Scalar => "scalar",
            Self::Vector => "vector",
            Self::Matrix => "matrix",
            Self::Array => "array",
            Self::Struct => "struct",
        }
    }
}

fn reject(kind: Kind, rule: Rule) -> ContractError {
    rule_violation(kind.word(), rule, None)
}

/// `n` を `k` の倍数へ切り上げる。溢れるか上限を超えたら `None`。
fn round_up(k: u32, n: u32) -> Option<u32> {
    n.checked_next_multiple_of(k).filter(|v| *v <= MAX_BYTES)
}

fn width(scalar: WgslScalar) -> Option<u32> {
    match scalar {
        WgslScalar::Bool => None,
        WgslScalar::I32 | WgslScalar::U32 | WgslScalar::F32 => Some(4),
        WgslScalar::F16 | WgslScalar::I16 | WgslScalar::U16 => Some(2),
        WgslScalar::F64 | WgslScalar::I64 | WgslScalar::U64 => Some(8),
    }
}

/// 整列と大きさの組。構造体のメンバーや配列の要素にする値を下から組み立てる。
///
/// `atomic<T>` は `T` の値をそのまま使う。
///
/// ```
/// use fandhe_silicon_core::wgsl::{HostLayout, WgslScalar};
///
/// let v = HostLayout::vector(3, WgslScalar::F32).unwrap();
/// assert_eq!(v.align(), 16);
/// assert_eq!(v.size(), Some(12));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostLayout {
    kind: Kind,
    align: u32,
    size: Option<u32>,
    /// 実行時の長さの配列を 1 要素と数えた大きさ。大きさが決まっていれば `size` と同じ。
    /// 上限（[`MAX_BYTES`]）を超えることがあるので `u64` で持つ。
    min_size: u64,
    uniform_ok: bool,
}

/// 構造体のメンバー 1 つ。型の値と、`@size`・`@align` の属性を持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct StructMember {
    layout: HostLayout,
    size: Option<u32>,
    align: Option<u32>,
}

impl StructMember {
    /// 属性なしのメンバー。
    pub const fn new(layout: HostLayout) -> Self {
        Self {
            layout,
            size: None,
            align: None,
        }
    }

    /// `@size` を付ける。値の検査は [`HostLayout::structure`] が行う。
    pub const fn with_size(mut self, size: u32) -> Self {
        self.size = Some(size);
        self
    }

    /// `@align` を付ける。値の検査は [`HostLayout::structure`] が行う。
    pub const fn with_align(mut self, align: u32) -> Self {
        self.align = Some(align);
        self
    }
}

impl HostLayout {
    /// ホストと共有しない `bool` の整列と大きさ（どちらも 1）。crate の中の検証だけで使う。
    pub(super) const fn unshared_bool() -> Self {
        Self {
            kind: Kind::Scalar,
            align: 1,
            size: Some(1),
            min_size: 1,
            uniform_ok: false,
        }
    }

    /// ホストと共有しない `bool` のベクトルの整列（1）と大きさ（成分数）。crate の中の検証だけで使う。
    pub(super) const fn unshared_bool_vector(size: u32) -> Self {
        Self {
            kind: Kind::Vector,
            align: 1,
            size: Some(size),
            min_size: size as u64,
            uniform_ok: false,
        }
    }

    /// 数値型。`Bool` は拒む。
    pub fn scalar(scalar: WgslScalar) -> Result<Self, ContractError> {
        let w = width(scalar).ok_or_else(|| reject(Kind::Scalar, Rule::Type))?;
        Ok(Self {
            kind: Kind::Scalar,
            align: w,
            size: Some(w),
            min_size: u64::from(w),
            uniform_ok: true,
        })
    }

    /// ベクトル。成分数は 2〜4、`Bool` は拒む。
    pub fn vector(size: u32, scalar: WgslScalar) -> Result<Self, ContractError> {
        let w = width(scalar).ok_or_else(|| reject(Kind::Vector, Rule::Type))?;
        if !(2..=4).contains(&size) {
            return Err(reject(Kind::Vector, Rule::Layout));
        }
        let align = if size == 2 { 2 * w } else { 4 * w };
        Ok(Self {
            kind: Kind::Vector,
            align,
            size: Some(size * w),
            min_size: u64::from(size * w),
            uniform_ok: true,
        })
    }

    /// 行列。列数・行数は 2〜4、成分は `F16`・`F32`・`F64` に限る。
    pub fn matrix(columns: u32, rows: u32, scalar: WgslScalar) -> Result<Self, ContractError> {
        let w = match scalar {
            WgslScalar::F16 | WgslScalar::F32 | WgslScalar::F64 => width(scalar),
            _ => None,
        }
        .ok_or_else(|| reject(Kind::Matrix, Rule::Type))?;
        if !(2..=4).contains(&columns) || !(2..=4).contains(&rows) {
            return Err(reject(Kind::Matrix, Rule::Layout));
        }
        let align = if rows == 2 { 2 * w } else { 4 * w };
        let stride = round_up(align, rows * w).ok_or_else(|| reject(Kind::Matrix, Rule::Layout))?;
        Ok(Self {
            kind: Kind::Matrix,
            align,
            size: Some(columns * stride),
            min_size: u64::from(columns * stride),
            uniform_ok: true,
        })
    }

    /// 配列。`count` が `None` なら実行時の長さ。
    ///
    /// 個数 0、要素が実行時の長さ（実行時の長さを持つ構造体を含む）、
    /// 大きさの溢れ・上限超えは拒む。
    pub fn array(element: &HostLayout, count: Option<u32>) -> Result<Self, ContractError> {
        let layout_error = || reject(Kind::Array, Rule::Layout);
        let element_size = element.size.ok_or_else(layout_error)?;
        if count == Some(0) {
            return Err(layout_error());
        }
        let stride = round_up(element.align, element_size).ok_or_else(layout_error)?;
        let size = match count {
            Some(c) => Some(
                stride
                    .checked_mul(c)
                    .filter(|v| *v <= MAX_BYTES)
                    .ok_or_else(layout_error)?,
            ),
            None => None,
        };
        let uniform_unit = element.align.max(16);
        Ok(Self {
            kind: Kind::Array,
            align: element.align,
            size,
            min_size: u64::from(size.unwrap_or(stride)),
            uniform_ok: element.uniform_ok && stride % uniform_unit == 0,
        })
    }

    /// 構造体。メンバーを先頭から順に 1 回だけ走査する。
    ///
    /// 空、`@align` が 2 の冪でない・元の整列より小さい、`@size` が元の大きさより小さい、
    /// 実行時の長さのメンバーが最後でない・`@size` が付く・配列でない場合は拒む。
    /// uniform の規則に外れても組み立ては通り、[`check_host_layout`] が返す。
    pub fn structure(members: &[StructMember]) -> Result<Self, ContractError> {
        Self::arrange(members, &mut |_| {})
    }

    /// [`Self::structure`] の本体。メンバーの offset を宣言の順に `placed` へ渡す。
    fn arrange(
        members: &[StructMember],
        placed: &mut dyn FnMut(u32),
    ) -> Result<Self, ContractError> {
        let layout_error = || reject(Kind::Struct, Rule::Layout);
        if members.is_empty() {
            return Err(layout_error());
        }
        let mut align = 1u32;
        let mut end = 0u32;
        // 最後の実行時の長さのメンバーの 1 要素分。
        let mut tail = 0u64;
        let mut runtime = false;
        let mut uniform_ok = true;
        // 直前のメンバーが構造体のときの (offset, 型の大きさ)。
        let mut prev_struct: Option<(u32, u32)> = None;
        for (index, member) in members.iter().enumerate() {
            let is_last = index + 1 == members.len();
            let base = member.layout;
            let eff_align = match member.align {
                Some(a) if !a.is_power_of_two() || a < base.align => return Err(layout_error()),
                Some(a) => a,
                None => base.align,
            };
            if eff_align > MAX_BYTES {
                return Err(layout_error());
            }
            let eff_size = match (member.size, base.size) {
                (Some(_), None) => return Err(layout_error()),
                (Some(s), Some(b)) if s < b => return Err(layout_error()),
                (Some(s), Some(_)) => Some(s),
                (None, b) => b,
            };
            if eff_size.is_none() && (!is_last || base.kind == Kind::Struct) {
                return Err(layout_error());
            }
            let offset = round_up(eff_align, end).ok_or_else(layout_error)?;
            placed(offset);
            end = match eff_size {
                Some(s) => offset
                    .checked_add(s)
                    .filter(|v| *v <= MAX_BYTES)
                    .ok_or_else(layout_error)?,
                None => {
                    runtime = true;
                    tail = base.min_size;
                    offset
                }
            };
            uniform_ok &= base.uniform_ok;
            if matches!(base.kind, Kind::Array | Kind::Struct) && offset % 16 != 0 {
                uniform_ok = false;
            }
            if let Some((prev_offset, prev_size)) = prev_struct {
                let gap = round_up(16, prev_size);
                if gap.is_none_or(|g| offset - prev_offset < g) {
                    uniform_ok = false;
                }
            }
            prev_struct = match (base.kind, base.size) {
                (Kind::Struct, Some(s)) => Some((offset, s)),
                _ => None,
            };
            align = align.max(eff_align);
        }
        let size = if runtime {
            None
        } else {
            Some(round_up(align, end).ok_or_else(layout_error)?)
        };
        // どの項も `i32::MAX` 以下なので `u64` では溢れない。
        let min_size = (u64::from(end) + tail).next_multiple_of(u64::from(align));
        Ok(Self {
            kind: Kind::Struct,
            align,
            size,
            min_size,
            uniform_ok,
        })
    }

    /// 整列（バイト）。
    pub const fn align(&self) -> u32 {
        self.align
    }

    /// 大きさ（バイト）。実行時の長さなら `None`。
    pub const fn size(&self) -> Option<u32> {
        self.size
    }

    /// 実行時の長さの配列を 1 要素と数えた大きさ（バイト）。束縛に要る最小の大きさ。
    pub(super) const fn min_size(&self) -> u64 {
        self.min_size
    }
}

/// 構造体のメンバーの offset（バイト、宣言の順）。拒否は [`HostLayout::structure`] と同じ。
pub(super) fn member_offsets(members: &[StructMember]) -> Result<Vec<u32>, ContractError> {
    let mut offsets = Vec::with_capacity(members.len());
    HostLayout::arrange(members, &mut |offset| offsets.push(offset))?;
    Ok(offsets)
}

/// 組み立てた値がアドレス空間の規則に合うかを照らす。
///
/// 照らす順は、空間、アクセス、レイアウト。
/// `Storage(Read)`・`Storage(ReadWrite)` は実行時の長さでも通る。
/// `Uniform` は大きさが決まり、途中のどの段も uniform の規則を満たすことを求める。
/// `Immediate` は大きさが決まっていることを求める。
/// `Storage(Write)` は `access mode`、ほかの空間は `address space` で拒む。
/// レイアウトの拒否の語は、渡した値のいちばん外側の種類になる。
pub fn check_host_layout(layout: &HostLayout, space: AddressSpace) -> Result<(), ContractError> {
    let ok = match space {
        AddressSpace::Storage(AccessMode::Write) => {
            return Err(rule_violation("storage", Rule::AccessMode, None));
        }
        AddressSpace::Storage(_) => true,
        AddressSpace::Uniform => layout.size.is_some() && layout.uniform_ok,
        AddressSpace::Immediate => layout.size.is_some(),
        other => return Err(rule_violation(other.name(), Rule::AddressSpace, None)),
    };
    if ok {
        Ok(())
    } else {
        Err(reject(layout.kind, Rule::Layout))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use WgslScalar::{Bool, F16, F32, F64, I16, I32, I64, U16, U32, U64};

    fn reason(e: ContractError) -> String {
        match e {
            ContractError::ArtifactRejected { kind, reason } => {
                assert_eq!(kind, "wgsl");
                reason
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    fn sc(s: WgslScalar) -> HostLayout {
        HostLayout::scalar(s).unwrap()
    }

    fn vec_(n: u32, s: WgslScalar) -> HostLayout {
        HostLayout::vector(n, s).unwrap()
    }

    fn m(l: HostLayout) -> StructMember {
        StructMember::new(l)
    }

    fn st(members: &[StructMember]) -> HostLayout {
        HostLayout::structure(members).unwrap()
    }

    const STORAGE: AddressSpace = AddressSpace::Storage(AccessMode::Read);

    fn dims(l: &HostLayout) -> (u32, Option<u32>) {
        (l.align(), l.size())
    }

    // TASK-1625
    #[test]
    fn scalar_widths() {
        for (s, w) in [
            (I32, 4),
            (U32, 4),
            (F32, 4),
            (F16, 2),
            (I16, 2),
            (U16, 2),
            (F64, 8),
            (I64, 8),
            (U64, 8),
        ] {
            assert_eq!(dims(&sc(s)), (w, Some(w)));
        }
        assert_eq!(
            reason(HostLayout::scalar(Bool).unwrap_err()),
            "language rule not satisfied: scalar: type"
        );
    }

    // TASK-1625
    #[test]
    fn vector_table() {
        for (s, w) in [(F16, 2u32), (F32, 4), (F64, 8)] {
            assert_eq!(dims(&vec_(2, s)), (2 * w, Some(2 * w)));
            assert_eq!(dims(&vec_(3, s)), (4 * w, Some(3 * w)));
            assert_eq!(dims(&vec_(4, s)), (4 * w, Some(4 * w)));
            for n in [0, 1, 5] {
                assert_eq!(
                    reason(HostLayout::vector(n, s).unwrap_err()),
                    "language rule not satisfied: vector: layout"
                );
            }
        }
        assert_eq!(
            reason(HostLayout::vector(3, Bool).unwrap_err()),
            "language rule not satisfied: vector: type"
        );
        assert_eq!(
            reason(HostLayout::vector(5, Bool).unwrap_err()),
            "language rule not satisfied: vector: type"
        );
    }

    // TASK-1625
    #[test]
    fn matrix_table() {
        let mat = |c, r, s| dims(&HostLayout::matrix(c, r, s).unwrap());
        assert_eq!(mat(2, 2, F32), (8, Some(16)));
        assert_eq!(mat(3, 3, F32), (16, Some(48)));
        assert_eq!(mat(4, 3, F32), (16, Some(64)));
        assert_eq!(mat(2, 3, F32), (16, Some(32)));
        assert_eq!(mat(3, 2, F32), (8, Some(24)));
        assert_eq!(mat(4, 4, F32), (16, Some(64)));
        assert_eq!(mat(2, 2, F16), (4, Some(8)));
        assert_eq!(mat(3, 3, F16), (8, Some(24)));
        assert_eq!(mat(4, 4, F16), (8, Some(32)));
        assert_eq!(mat(2, 2, F64), (16, Some(32)));
        assert_eq!(mat(3, 3, F64), (32, Some(96)));
        for (c, r) in [(1, 2), (2, 1), (5, 2), (2, 5), (0, 0)] {
            assert_eq!(
                reason(HostLayout::matrix(c, r, F32).unwrap_err()),
                "language rule not satisfied: matrix: layout"
            );
        }
        for s in [I32, U32, Bool, I16, U64] {
            assert_eq!(
                reason(HostLayout::matrix(2, 2, s).unwrap_err()),
                "language rule not satisfied: matrix: type"
            );
        }
        assert_eq!(
            reason(HostLayout::matrix(5, 5, I32).unwrap_err()),
            "language rule not satisfied: matrix: type"
        );
    }

    // TASK-1625
    #[test]
    fn array_layouts() {
        let a = HostLayout::array(&sc(F32), Some(4)).unwrap();
        assert_eq!(dims(&a), (4, Some(16)));
        assert!(check_host_layout(&a, STORAGE).is_ok());
        assert_eq!(
            reason(check_host_layout(&a, AddressSpace::Uniform).unwrap_err()),
            "language rule not satisfied: array: layout"
        );
        let v4 = HostLayout::array(&vec_(4, F32), Some(4)).unwrap();
        assert!(check_host_layout(&v4, STORAGE).is_ok());
        assert!(check_host_layout(&v4, AddressSpace::Uniform).is_ok());
        let v3 = HostLayout::array(&vec_(3, F32), Some(2)).unwrap();
        assert_eq!(v3.size(), Some(32));
    }

    // TASK-1625
    #[test]
    fn struct_sizes() {
        assert_eq!(dims(&st(&[m(vec_(3, F32)), m(sc(F32))])), (16, Some(16)));
        assert_eq!(dims(&st(&[m(sc(F32)), m(vec_(3, F32))])), (16, Some(32)));
        assert_eq!(dims(&st(&[m(sc(F32)), m(vec_(2, F32))])), (8, Some(16)));
    }

    // TASK-1625
    #[test]
    fn uniform_nested_struct() {
        let inner = st(&[m(sc(F32))]);
        let tight = st(&[m(sc(F32)), m(inner)]);
        assert!(check_host_layout(&tight, STORAGE).is_ok());
        assert_eq!(
            reason(check_host_layout(&tight, AddressSpace::Uniform).unwrap_err()),
            "language rule not satisfied: struct: layout"
        );
        let aligned = st(&[m(sc(F32)), m(inner).with_align(16)]);
        assert!(check_host_layout(&aligned, AddressSpace::Uniform).is_ok());

        let before = st(&[m(inner), m(sc(F32))]);
        assert!(check_host_layout(&before, STORAGE).is_ok());
        assert!(check_host_layout(&before, AddressSpace::Uniform).is_err());
        let spaced = st(&[m(inner), m(sc(F32)).with_align(16)]);
        assert!(check_host_layout(&spaced, AddressSpace::Uniform).is_ok());
    }

    // TASK-1625
    #[test]
    fn uniform_nested_array_rejected() {
        let a = HostLayout::array(&sc(F32), Some(4)).unwrap();
        let s = st(&[m(a)]);
        assert!(check_host_layout(&s, STORAGE).is_ok());
        assert!(check_host_layout(&s, AddressSpace::Uniform).is_err());
        let outer = HostLayout::array(&s, Some(2)).unwrap();
        assert!(check_host_layout(&outer, AddressSpace::Uniform).is_err());
    }

    // TASK-1625
    #[test]
    fn attributes() {
        for bad in [0, 3, 6] {
            assert!(HostLayout::structure(&[m(sc(F32)).with_align(bad)]).is_err());
        }
        assert!(HostLayout::structure(&[m(vec_(4, F32)).with_align(8)]).is_err());
        assert!(HostLayout::structure(&[m(vec_(4, F32)).with_size(8)]).is_err());
        assert_eq!(
            reason(HostLayout::structure(&[m(sc(F32)).with_size(2)]).unwrap_err()),
            "language rule not satisfied: struct: layout"
        );
        let s = st(&[m(sc(F32)).with_size(32), m(sc(F32))]);
        assert_eq!(dims(&s), (4, Some(36)));
        let a = st(&[m(sc(F32)), m(sc(F32)).with_align(16)]);
        assert_eq!(dims(&a), (16, Some(32)));
    }

    // TASK-1625
    #[test]
    fn runtime_length() {
        let rt = HostLayout::array(&sc(F32), None).unwrap();
        assert_eq!(rt.size(), None);
        let s = st(&[m(sc(U32)), m(rt)]);
        assert_eq!(dims(&s), (4, None));
        assert!(check_host_layout(&s, STORAGE).is_ok());
        assert!(check_host_layout(&s, AddressSpace::Storage(AccessMode::ReadWrite)).is_ok());
        assert_eq!(
            reason(check_host_layout(&s, AddressSpace::Uniform).unwrap_err()),
            "language rule not satisfied: struct: layout"
        );
        assert!(check_host_layout(&s, AddressSpace::Immediate).is_err());
        assert!(check_host_layout(&rt, AddressSpace::Immediate).is_err());

        assert!(HostLayout::structure(&[m(rt), m(sc(U32))]).is_err());
        assert!(HostLayout::structure(&[m(rt).with_size(16)]).is_err());
        assert!(HostLayout::array(&rt, Some(2)).is_err());
        assert!(HostLayout::array(&s, Some(2)).is_err());
        assert!(HostLayout::array(&s, None).is_err());
        assert!(HostLayout::structure(&[m(s)]).is_err());
    }

    // TASK-1629: 実行時の長さの配列は 1 要素、構造体は最後に整列まで切り上げた大きさ。
    #[test]
    fn minimum_sizes() {
        let rt = |l: HostLayout| HostLayout::array(&l, None).unwrap();
        for (layout, want) in [
            (sc(U32), 4),
            (sc(F16), 2),
            (vec_(3, F32), 12),
            (HostLayout::matrix(3, 3, F32).unwrap(), 48),
            (HostLayout::array(&vec_(3, F32), Some(5)).unwrap(), 80),
            (st(&[m(vec_(3, F32)), m(sc(U32))]), 16),
            (st(&[m(sc(U32)).with_size(20)]), 20),
            (rt(sc(U32)), 4),
            (rt(sc(F16)), 2),
            (rt(vec_(3, F32)), 16),
            (rt(HostLayout::array(&sc(U32), Some(3)).unwrap()), 12),
            (st(&[m(sc(U32)), m(rt(sc(U32)))]), 8),
            (st(&[m(sc(U32)), m(rt(vec_(4, F32)))]), 32),
            // 末尾の切り上げ。12 + 4 = 16、16 + 4 = 20 を 16 の倍数へ。
            (st(&[m(vec_(3, F32)), m(rt(sc(U32)))]), 16),
            (st(&[m(vec_(4, F32)), m(rt(sc(U32)))]), 32),
            (st(&[m(sc(U32)), m(rt(sc(U32))).with_align(16)]), 32),
        ] {
            assert_eq!(layout.min_size(), want, "{layout:?}");
        }
        // 最小の大きさだけが違う 2 つは等しくない。
        let short = st(&[m(sc(U32)), m(rt(sc(U32)))]);
        let long = st(&[m(sc(U32)), m(sc(U32)), m(rt(sc(U32)))]);
        assert_eq!(dims(&short), dims(&long));
        assert_ne!(short, long);
    }

    // TASK-1629: 1 要素分を足すと上限を超える構造体も、これまでどおり通り、大きさは溢れない。
    #[test]
    fn minimum_size_above_the_limit() {
        let head = 2_147_483_616;
        let tail = HostLayout::array(&sc(U32), Some(100)).unwrap();
        let s = st(&[
            m(sc(U32)).with_size(head),
            m(HostLayout::array(&tail, None).unwrap()),
        ]);
        assert_eq!(dims(&s), (4, None));
        assert_eq!(s.min_size(), 2_147_484_016);
    }

    // TASK-1625
    #[test]
    fn bounds() {
        assert!(HostLayout::array(&sc(F32), Some(0)).is_err());
        assert!(HostLayout::structure(&[]).is_err());
        let v4 = vec_(4, F32);
        assert!(HostLayout::array(&v4, Some(0x0800_0000)).is_err());
        assert_eq!(
            HostLayout::array(&v4, Some(0x07ff_ffff)).unwrap().size(),
            Some(0x7fff_fff0)
        );
        let big = HostLayout::array(&v4, Some(0x07ff_ffff)).unwrap();
        assert!(HostLayout::array(&big, Some(u32::MAX)).is_err());
        assert!(HostLayout::array(&big, Some(2)).is_err());
        assert!(HostLayout::structure(&[m(big), m(big)]).is_err());
        assert!(HostLayout::structure(&[m(sc(F32)).with_size(u32::MAX)]).is_err());
        assert!(HostLayout::structure(&[m(sc(F32)).with_align(1 << 31)]).is_err());
        assert!(HostLayout::structure(&[m(sc(F32)), m(sc(F32)).with_align(1 << 30)]).is_err());
    }

    // TASK-1625
    #[test]
    fn spaces() {
        let l = sc(F32);
        assert!(check_host_layout(&l, AddressSpace::Uniform).is_ok());
        assert!(check_host_layout(&l, AddressSpace::Immediate).is_ok());
        for (space, word) in [
            (AddressSpace::Function, "function"),
            (AddressSpace::Private, "private"),
            (AddressSpace::Workgroup, "workgroup"),
            (AddressSpace::TaskPayload, "task_payload"),
            (AddressSpace::RayPayload, "ray_payload"),
            (AddressSpace::IncomingRayPayload, "incoming_ray_payload"),
        ] {
            assert_eq!(
                reason(check_host_layout(&l, space).unwrap_err()),
                format!("language rule not satisfied: {word}: address space")
            );
        }
        assert_eq!(
            reason(check_host_layout(&l, AddressSpace::Storage(AccessMode::Write)).unwrap_err()),
            "language rule not satisfied: storage: access mode"
        );
    }

    // TASK-1625
    #[test]
    fn deep_nesting() {
        let mut s = sc(F32);
        for _ in 0..10_000 {
            s = st(&[m(s)]);
        }
        assert_eq!(dims(&s), (4, Some(4)));
        assert!(check_host_layout(&s, STORAGE).is_ok());
    }
}
