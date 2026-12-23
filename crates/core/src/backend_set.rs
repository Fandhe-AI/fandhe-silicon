//! 背後実装の種類 [`BackendKind`] を要素にする集合の型（TASK-139）。
//!
//! 要素ごとに 1 bit を割り当て、`BackendKind` の宣言の順に下位から並べる。
//! `from_bits_retain` は未知の bit を保ち、`from_bits_truncate` は落とし、
//! `from_bits` は未知の bit があれば `None` で拒む。

use crate::capability::BackendKind;

/// 既知の要素の bit の和。各要素の bit 定数の和として作る。
const KNOWN: u32 = BackendSet::METAL.bits
    | BackendSet::VULKAN.bits
    | BackendSet::CUDA.bits
    | BackendSet::DX12_COMPUTE.bits
    | BackendSet::GL.bits;

/// 背後実装の種類の集合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BackendSet {
    bits: u32,
}

impl BackendSet {
    /// Metal だけの集合（bit 0）。
    pub const METAL: Self = Self { bits: 1 << 0 };
    /// Vulkan だけの集合（bit 1）。
    pub const VULKAN: Self = Self { bits: 1 << 1 };
    /// CUDA だけの集合（bit 2）。
    pub const CUDA: Self = Self { bits: 1 << 2 };
    /// DX12 の compute だけの集合（bit 3）。
    pub const DX12_COMPUTE: Self = Self { bits: 1 << 3 };
    /// GL と GLES だけの集合（bit 4）。
    pub const GL: Self = Self { bits: 1 << 4 };

    /// 既知の全要素を持つ集合を返す。
    pub const fn all() -> Self {
        Self { bits: KNOWN }
    }

    /// 要素を持たない集合を返す。
    pub const fn empty() -> Self {
        Self { bits: 0 }
    }

    /// 持っている bit をそのまま返す（未知の bit も含む）。
    pub const fn bits(self) -> u32 {
        self.bits
    }

    /// bit から作る。既知の外の bit が 1 つでもあれば `None`。
    pub const fn from_bits(bits: u32) -> Option<Self> {
        if bits & !KNOWN == 0 {
            Some(Self { bits })
        } else {
            None
        }
    }

    /// bit から作る。未知の bit も保つ。
    ///
    /// 未知の bit を持つ集合は `is_all` が真でも `to_kind` が `None` になるなど、
    /// 既知の要素だけの集合と振る舞いが分かれる。外から受けた bit には
    /// [`Self::from_bits`] か [`Self::from_bits_truncate`] を使い、
    /// この口は未知の bit を意図して保つ箇所に限る。
    pub const fn from_bits_retain(bits: u32) -> Self {
        Self { bits }
    }

    /// bit から作る。未知の bit は落とす。
    pub const fn from_bits_truncate(bits: u32) -> Self {
        Self { bits: bits & KNOWN }
    }

    /// `other` の要素をすべて持つなら真。`other` が空なら常に真。
    pub const fn contains(self, other: Self) -> bool {
        self.bits & other.bits == other.bits
    }

    /// `other` と共通の要素があれば真。`other` が空なら偽。
    pub const fn intersects(self, other: Self) -> bool {
        self.bits & other.bits != 0
    }

    /// 既知の全要素を持つなら真。未知の bit が残っていても真になる。
    pub const fn is_all(self) -> bool {
        self.bits & KNOWN == KNOWN
    }

    /// bit が 0 なら真。未知の bit だけの集合は偽。
    pub const fn is_empty(self) -> bool {
        self.bits == 0
    }

    /// 定数名（`"METAL"`・`"VULKAN"`・`"CUDA"`・`"DX12_COMPUTE"`・`"GL"`）と
    /// 大小文字を区別して完全一致した 1 要素の集合を返す。一致しなければ `None`。
    pub const fn from_name(name: &str) -> Option<Self> {
        match name.as_bytes() {
            b"METAL" => Some(Self::METAL),
            b"VULKAN" => Some(Self::VULKAN),
            b"CUDA" => Some(Self::CUDA),
            b"DX12_COMPUTE" => Some(Self::DX12_COMPUTE),
            b"GL" => Some(Self::GL),
            _ => None,
        }
    }

    /// `kind` だけを持つ集合を返す。
    pub const fn from_kind(kind: BackendKind) -> Self {
        match kind {
            BackendKind::Metal => Self::METAL,
            BackendKind::Vulkan => Self::VULKAN,
            BackendKind::Cuda => Self::CUDA,
            BackendKind::Dx12Compute => Self::DX12_COMPUTE,
            BackendKind::Gl => Self::GL,
        }
    }

    /// 既知の 1 要素だけを持つときその種類を返す。
    /// 0 要素・2 要素以上・未知の bit を含む集合は `None`。
    pub const fn to_kind(self) -> Option<BackendKind> {
        if self.bits == Self::METAL.bits {
            Some(BackendKind::Metal)
        } else if self.bits == Self::VULKAN.bits {
            Some(BackendKind::Vulkan)
        } else if self.bits == Self::CUDA.bits {
            Some(BackendKind::Cuda)
        } else if self.bits == Self::DX12_COMPUTE.bits {
            Some(BackendKind::Dx12Compute)
        } else if self.bits == Self::GL.bits {
            Some(BackendKind::Gl)
        } else {
            None
        }
    }

    /// 既知の要素の宣言の順の表。列挙の順と名前を決める。
    const NAMED: [(&'static str, Self); 5] = [
        ("METAL", Self::METAL),
        ("VULKAN", Self::VULKAN),
        ("CUDA", Self::CUDA),
        ("DX12_COMPUTE", Self::DX12_COMPUTE),
        ("GL", Self::GL),
    ];

    /// 既知の要素のうち持っていないものの集合を返す。未知の bit は結果に残らない。
    pub const fn complement(self) -> Self {
        Self {
            bits: !self.bits & KNOWN,
        }
    }

    /// `self` から `other` の bit を除いた集合を返す。
    /// `other` の未知の bit も `self` から落ちる。
    pub const fn difference(self, other: Self) -> Self {
        Self {
            bits: self.bits & !other.bits,
        }
    }

    /// 両方が持つ bit の集合を返す。未知の bit も bit の演算どおりに扱う。
    pub const fn intersection(self, other: Self) -> Self {
        Self {
            bits: self.bits & other.bits,
        }
    }

    /// どちらか一方だけが持つ bit の集合を返す。未知の bit も bit の演算どおりに扱う。
    pub const fn symmetric_difference(self, other: Self) -> Self {
        Self {
            bits: self.bits ^ other.bits,
        }
    }

    /// どちらかが持つ bit の集合を返す。未知の bit も保つ。
    pub const fn union(self, other: Self) -> Self {
        Self {
            bits: self.bits | other.bits,
        }
    }

    /// `other` の要素を加える（`union` と同じ結果）。
    pub const fn insert(&mut self, other: Self) {
        self.bits |= other.bits;
    }

    /// `other` の要素を除く（`difference` と同じ結果）。
    pub const fn remove(&mut self, other: Self) {
        self.bits &= !other.bits;
    }

    /// `value` が真なら `other` を加え、偽なら除く。
    pub const fn set(&mut self, other: Self, value: bool) {
        if value {
            self.insert(other);
        } else {
            self.remove(other);
        }
    }

    /// `other` の要素の有無を反転する（`symmetric_difference` と同じ結果）。
    pub const fn toggle(&mut self, other: Self) {
        self.bits ^= other.bits;
    }

    /// 持っている既知の要素を宣言の順に 1 要素の集合として返す。
    /// 未知の bit があれば、末尾にそれらをまとめた 1 つの値を返す。
    pub fn iter(self) -> impl Iterator<Item = Self> {
        let unknown = self.bits & !KNOWN;
        self.iter_names()
            .map(|(_, s)| s)
            .chain((unknown != 0).then(|| Self::from_bits_retain(unknown)))
    }

    /// 持っている既知の要素を宣言の順に `(名前, 1 要素の集合)` として返す。
    /// 未知の bit は返さない。名前は [`Self::from_name`] が受ける字句。
    pub fn iter_names(self) -> impl Iterator<Item = (&'static str, Self)> {
        Self::NAMED
            .into_iter()
            .filter(move |&(_, s)| self.contains(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNKNOWN: u32 = 1 << 20;

    #[test]
    fn all_and_empty() {
        assert_eq!(BackendSet::all().bits(), 0b1_1111);
        assert_eq!(BackendSet::empty().bits(), 0);
    }

    #[test]
    fn bit_values_follow_declaration_order() {
        assert_eq!(BackendSet::METAL.bits(), 1);
        assert_eq!(BackendSet::VULKAN.bits(), 2);
        assert_eq!(BackendSet::CUDA.bits(), 4);
        assert_eq!(BackendSet::DX12_COMPUTE.bits(), 8);
        assert_eq!(BackendSet::GL.bits(), 16);
        assert_eq!(BackendSet::from_bits_retain(UNKNOWN).bits(), UNKNOWN);
    }

    #[test]
    fn from_bits_rejects_unknown() {
        assert!(BackendSet::from_bits(0).is_some());
        assert_eq!(BackendSet::from_bits(0b1_1111), Some(BackendSet::all()));
        assert!(BackendSet::from_bits(1 << 5).is_none());
        assert!(BackendSet::from_bits(1 | UNKNOWN).is_none());
    }

    #[test]
    fn retain_keeps_and_truncate_drops_unknown() {
        assert_eq!(
            BackendSet::from_bits_retain(1 | UNKNOWN).bits(),
            1 | UNKNOWN
        );
        assert_eq!(
            BackendSet::from_bits_truncate(1 | UNKNOWN),
            BackendSet::METAL
        );
    }

    #[test]
    fn contains_cases() {
        let all = BackendSet::all();
        assert!(all.contains(BackendSet::CUDA));
        assert!(!BackendSet::CUDA.contains(all));
        for s in [all, BackendSet::METAL, BackendSet::empty()] {
            assert!(s.contains(BackendSet::empty()));
        }
        let a = BackendSet::from_bits_retain(1 | UNKNOWN);
        let b = BackendSet::from_bits_retain(UNKNOWN);
        assert!(a.contains(b));
        assert!(!b.contains(a));
    }

    #[test]
    fn intersects_cases() {
        assert!(BackendSet::all().intersects(BackendSet::VULKAN));
        assert!(!BackendSet::METAL.intersects(BackendSet::VULKAN));
        assert!(!BackendSet::all().intersects(BackendSet::empty()));
    }

    #[test]
    fn is_all_cases() {
        assert!(BackendSet::all().is_all());
        assert!(BackendSet::from_bits_retain(0b1_1111 | UNKNOWN).is_all());
        assert!(!BackendSet::from_bits_retain(0b0111).is_all());
    }

    #[test]
    fn is_empty_cases() {
        assert!(BackendSet::empty().is_empty());
        assert!(!BackendSet::from_bits_retain(UNKNOWN).is_empty());
        assert!(!BackendSet::METAL.is_empty());
    }

    #[test]
    fn from_name_cases() {
        assert_eq!(BackendSet::from_name("METAL"), Some(BackendSet::METAL));
        assert_eq!(BackendSet::from_name("VULKAN"), Some(BackendSet::VULKAN));
        assert_eq!(BackendSet::from_name("CUDA"), Some(BackendSet::CUDA));
        assert_eq!(
            BackendSet::from_name("DX12_COMPUTE"),
            Some(BackendSet::DX12_COMPUTE)
        );
        assert_eq!(BackendSet::from_name("GL"), Some(BackendSet::GL));
        for n in ["", "metal", "gl", "DX12", "UNKNOWN"] {
            assert_eq!(BackendSet::from_name(n), None);
        }
    }

    /// `BackendKind` に要素が増えるとここが網羅の誤りでコンパイルできなくなり、
    /// bit の割り当てと `KNOWN` の更新漏れに気づける。
    const fn declaration_index(kind: BackendKind) -> u32 {
        match kind {
            BackendKind::Metal => 0,
            BackendKind::Vulkan => 1,
            BackendKind::Cuda => 2,
            BackendKind::Dx12Compute => 3,
            BackendKind::Gl => 4,
        }
    }

    #[test]
    fn every_kind_has_its_declaration_order_bit() {
        let mut union = 0;
        for k in [
            BackendKind::Metal,
            BackendKind::Vulkan,
            BackendKind::Cuda,
            BackendKind::Dx12Compute,
            BackendKind::Gl,
        ] {
            let bits = BackendSet::from_kind(k).bits();
            assert_eq!(bits, 1 << declaration_index(k));
            union |= bits;
        }
        assert_eq!(union, BackendSet::all().bits());
    }

    #[test]
    fn kind_round_trip() {
        for k in [
            BackendKind::Metal,
            BackendKind::Vulkan,
            BackendKind::Cuda,
            BackendKind::Dx12Compute,
            BackendKind::Gl,
        ] {
            assert_eq!(BackendSet::from_kind(k).to_kind(), Some(k));
        }
    }

    #[test]
    fn to_kind_none_cases() {
        assert_eq!(BackendSet::empty().to_kind(), None);
        assert_eq!(BackendSet::from_bits_retain(1 | 2).to_kind(), None);
        assert_eq!(BackendSet::all().to_kind(), None);
        assert_eq!(BackendSet::from_bits_retain(UNKNOWN).to_kind(), None);
        assert_eq!(BackendSet::from_bits_retain(1 | UNKNOWN).to_kind(), None);
    }

    #[test]
    fn complement_cases() {
        assert_eq!(BackendSet::empty().complement(), BackendSet::all());
        assert_eq!(BackendSet::all().complement(), BackendSet::empty());
        let s = BackendSet::from_bits_retain(1 | UNKNOWN);
        assert_eq!(s.complement().bits(), 0b1_1110);
    }

    #[test]
    fn difference_cases() {
        assert_eq!(
            BackendSet::all().difference(BackendSet::METAL).bits(),
            0b1_1110
        );
        let s = BackendSet::from_bits_retain(1 | UNKNOWN);
        assert_eq!(
            s.difference(BackendSet::from_bits_retain(UNKNOWN)).bits(),
            1
        );
        assert_eq!(s.difference(BackendSet::METAL).bits(), UNKNOWN);
    }

    #[test]
    fn intersection_union_symmetric_difference() {
        let a = BackendSet::METAL.union(BackendSet::VULKAN);
        let b = BackendSet::VULKAN.union(BackendSet::CUDA);
        assert_eq!(a.intersection(b), BackendSet::VULKAN);
        assert_eq!(a.union(b).bits(), 0b0111);
        assert_eq!(a.symmetric_difference(b).bits(), 0b0101);
        let u = BackendSet::from_bits_retain(UNKNOWN);
        assert_eq!(a.union(u).bits(), 3 | UNKNOWN);
        assert_eq!(a.union(u).intersection(u).bits(), UNKNOWN);
        assert_eq!(a.union(u).intersection(a).bits(), 3);
        assert_eq!(a.union(u).symmetric_difference(u).bits(), 3);
        assert_eq!(a.symmetric_difference(u).bits(), 3 | UNKNOWN);
    }

    #[test]
    fn in_place_ops_match_pure_ops() {
        let base = BackendSet::from_bits_retain(0b0011 | UNKNOWN);
        let other = BackendSet::from_bits_retain(0b0110);
        let mut s = base;
        s.insert(other);
        assert_eq!(s, base.union(other));
        let mut s = base;
        s.remove(other);
        assert_eq!(s, base.difference(other));
        let mut s = base;
        s.toggle(other);
        assert_eq!(s, base.symmetric_difference(other));
        s.toggle(other);
        assert_eq!(s, base);
    }

    #[test]
    fn set_true_and_false() {
        let base = BackendSet::METAL;
        let mut s = base;
        s.set(BackendSet::CUDA, true);
        assert_eq!(s, base.union(BackendSet::CUDA));
        s.set(BackendSet::METAL, false);
        assert_eq!(s, BackendSet::CUDA);
    }

    #[test]
    fn iter_cases() {
        assert_eq!(BackendSet::empty().iter().count(), 0);
        let all: Vec<_> = BackendSet::all().iter().collect();
        assert_eq!(
            all,
            [
                BackendSet::METAL,
                BackendSet::VULKAN,
                BackendSet::CUDA,
                BackendSet::DX12_COMPUTE,
                BackendSet::GL
            ]
        );
        let mixed = BackendSet::from_bits_retain(1 | 4 | UNKNOWN);
        let v: Vec<_> = mixed.iter().collect();
        assert_eq!(
            v,
            [
                BackendSet::METAL,
                BackendSet::CUDA,
                BackendSet::from_bits_retain(UNKNOWN)
            ]
        );
        let only: Vec<_> = BackendSet::from_bits_retain(UNKNOWN).iter().collect();
        assert_eq!(only, [BackendSet::from_bits_retain(UNKNOWN)]);
    }

    #[test]
    fn iter_names_cases() {
        let all: Vec<_> = BackendSet::all().iter_names().collect();
        assert_eq!(
            all,
            [
                ("METAL", BackendSet::METAL),
                ("VULKAN", BackendSet::VULKAN),
                ("CUDA", BackendSet::CUDA),
                ("DX12_COMPUTE", BackendSet::DX12_COMPUTE),
                ("GL", BackendSet::GL)
            ]
        );
        let mixed = BackendSet::from_bits_retain(2 | UNKNOWN);
        let v: Vec<_> = mixed.iter_names().collect();
        assert_eq!(v, [("VULKAN", BackendSet::VULKAN)]);
        for (name, set) in BackendSet::all().iter_names() {
            assert_eq!(BackendSet::from_name(name), Some(set));
        }
    }
}
