//! instance の旗の集合の型 [`InstanceFlags`]（TASK-1390）。
//!
//! 旗ごとに 1 bit を割り当て、宣言の順に下位から並べる。
//! `from_bits_retain` は既知の外の bit を保ち、`from_bits_truncate` は落とし、
//! `from_bits` は既知の外の bit があれば `None` で拒む。

/// 既知の旗の bit の和。各旗の bit 定数の和として作る。
const KNOWN: u32 = InstanceFlags::DEBUG.bits
    | InstanceFlags::VALIDATION.bits
    | InstanceFlags::DISCARD_HAL_LABELS.bits
    | InstanceFlags::ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER.bits
    | InstanceFlags::GPU_BASED_VALIDATION.bits
    | InstanceFlags::VALIDATION_INDIRECT_CALL.bits
    | InstanceFlags::AUTOMATIC_TIMESTAMP_NORMALIZATION.bits
    | InstanceFlags::STRICT_WEBGPU_COMPLIANCE.bits;

/// instance の旗の集合。`Default` は旗を持たない空の集合。
///
/// ```
/// use fandhe_silicon_core::instance_flags::InstanceFlags;
///
/// assert_eq!(InstanceFlags::default(), InstanceFlags::empty());
/// assert!(InstanceFlags::default().is_empty());
/// assert_eq!(InstanceFlags::all().bits(), 0xFF);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct InstanceFlags {
    bits: u32,
}

impl InstanceFlags {
    /// debug の旗（bit 0）。
    pub const DEBUG: Self = Self { bits: 1 << 0 };
    /// validation の旗（bit 1）。
    pub const VALIDATION: Self = Self { bits: 1 << 1 };
    /// HAL のラベルを捨てる旗（bit 2）。
    pub const DISCARD_HAL_LABELS: Self = Self { bits: 1 << 2 };
    /// 基になる適合しない adapter を許す旗（bit 3）。
    pub const ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER: Self = Self { bits: 1 << 3 };
    /// GPU 側の validation の旗（bit 4）。
    ///
    /// 実行の性能とシェーダーのコンパイル時間を大きく変えうる。
    /// [`Self::effective`] は、これを含む値に `VALIDATION` を足す。
    pub const GPU_BASED_VALIDATION: Self = Self { bits: 1 << 4 };
    /// 間接呼び出しの validation の旗（bit 5）。
    pub const VALIDATION_INDIRECT_CALL: Self = Self { bits: 1 << 5 };
    /// timestamp の自動の正規化の旗（bit 6）。
    pub const AUTOMATIC_TIMESTAMP_NORMALIZATION: Self = Self { bits: 1 << 6 };
    /// 厳密な適合の旗（bit 7）。
    pub const STRICT_WEBGPU_COMPLIANCE: Self = Self { bits: 1 << 7 };

    /// 既知の全旗を持つ集合を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// assert_eq!(InstanceFlags::all().bits(), 0xFF);
    /// ```
    pub const fn all() -> Self {
        Self { bits: KNOWN }
    }

    /// 旗を持たない集合を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// assert_eq!(InstanceFlags::empty().bits(), 0);
    /// ```
    pub const fn empty() -> Self {
        Self { bits: 0 }
    }

    /// 持っている bit をそのまま返す（既知の外の bit も含む）。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// assert_eq!(InstanceFlags::VALIDATION.bits(), 2);
    /// ```
    pub const fn bits(self) -> u32 {
        self.bits
    }

    /// bit から作る。既知の外の bit が 1 つでもあれば `None`。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// assert_eq!(InstanceFlags::from_bits(1), Some(InstanceFlags::DEBUG));
    /// assert_eq!(InstanceFlags::from_bits(1 << 8), None);
    /// ```
    pub const fn from_bits(bits: u32) -> Option<Self> {
        if bits & !KNOWN == 0 {
            Some(Self { bits })
        } else {
            None
        }
    }

    /// bit から作る。既知の外の bit も保つ。
    ///
    /// 外から受けた bit には [`Self::from_bits`] か [`Self::from_bits_truncate`] を使い、
    /// この口は既知の外の bit を意図して保つ箇所に限る。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// let flags = InstanceFlags::from_bits_retain(1 | (1 << 8));
    /// assert_eq!(flags.bits(), 1 | (1 << 8));
    /// ```
    pub const fn from_bits_retain(bits: u32) -> Self {
        Self { bits }
    }

    /// bit から作る。既知の外の bit は落とす。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// let flags = InstanceFlags::from_bits_truncate(1 | (1 << 8));
    /// assert_eq!(flags, InstanceFlags::DEBUG);
    /// ```
    pub const fn from_bits_truncate(bits: u32) -> Self {
        Self { bits: bits & KNOWN }
    }

    /// 定数名と大小文字を区別して完全一致した 1 つの旗を返す。一致しなければ `None`。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// assert_eq!(InstanceFlags::from_name("DEBUG"), Some(InstanceFlags::DEBUG));
    /// assert_eq!(InstanceFlags::from_name("debug"), None);
    /// ```
    pub const fn from_name(name: &str) -> Option<Self> {
        match name.as_bytes() {
            b"DEBUG" => Some(Self::DEBUG),
            b"VALIDATION" => Some(Self::VALIDATION),
            b"DISCARD_HAL_LABELS" => Some(Self::DISCARD_HAL_LABELS),
            b"ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER" => {
                Some(Self::ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER)
            }
            b"GPU_BASED_VALIDATION" => Some(Self::GPU_BASED_VALIDATION),
            b"VALIDATION_INDIRECT_CALL" => Some(Self::VALIDATION_INDIRECT_CALL),
            b"AUTOMATIC_TIMESTAMP_NORMALIZATION" => Some(Self::AUTOMATIC_TIMESTAMP_NORMALIZATION),
            b"STRICT_WEBGPU_COMPLIANCE" => Some(Self::STRICT_WEBGPU_COMPLIANCE),
            _ => None,
        }
    }

    /// `other` の旗をすべて持つなら真。`other` が空なら常に真。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// assert!(InstanceFlags::debugging().contains(InstanceFlags::DEBUG));
    /// assert!(!InstanceFlags::DEBUG.contains(InstanceFlags::VALIDATION));
    /// assert!(InstanceFlags::empty().contains(InstanceFlags::empty()));
    /// ```
    pub const fn contains(self, other: Self) -> bool {
        self.bits & other.bits == other.bits
    }

    /// `other` と共通の旗があれば真。`other` が空なら偽。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// assert!(InstanceFlags::debugging().intersects(InstanceFlags::VALIDATION));
    /// assert!(!InstanceFlags::debugging().intersects(InstanceFlags::empty()));
    /// ```
    pub const fn intersects(self, other: Self) -> bool {
        self.bits & other.bits != 0
    }

    /// 既知の全旗を持つなら真。既知の外の bit が残っていても真になる。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// assert!(InstanceFlags::from_bits_retain(0xFF | (1 << 8)).is_all());
    /// assert!(!InstanceFlags::DEBUG.is_all());
    /// ```
    pub const fn is_all(self) -> bool {
        self.bits & KNOWN == KNOWN
    }

    /// bit が 0 なら真。既知の外の bit だけの集合は偽。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// assert!(InstanceFlags::empty().is_empty());
    /// assert!(!InstanceFlags::DEBUG.is_empty());
    /// ```
    pub const fn is_empty(self) -> bool {
        self.bits == 0
    }

    /// どちらかが持つ旗の集合を返す。既知の外の bit も保つ。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// let flags = InstanceFlags::DEBUG.union(InstanceFlags::VALIDATION);
    /// assert_eq!(flags.bits(), 0b11);
    /// ```
    pub const fn union(self, other: Self) -> Self {
        Self {
            bits: self.bits | other.bits,
        }
    }

    /// 両方が持つ旗の集合を返す。既知の外の bit も bit の演算どおりに扱う。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// let flags = InstanceFlags::debugging().intersection(InstanceFlags::VALIDATION);
    /// assert_eq!(flags, InstanceFlags::VALIDATION);
    /// ```
    pub const fn intersection(self, other: Self) -> Self {
        Self {
            bits: self.bits & other.bits,
        }
    }

    /// `self` から `other` の旗を除いた集合を返す。
    /// `other` の既知の外の bit も `self` から落ちる。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// let flags = InstanceFlags::debugging().difference(InstanceFlags::DEBUG);
    /// assert!(!flags.contains(InstanceFlags::DEBUG));
    /// assert!(flags.contains(InstanceFlags::VALIDATION));
    /// ```
    pub const fn difference(self, other: Self) -> Self {
        Self {
            bits: self.bits & !other.bits,
        }
    }

    /// 既知の旗のうち持っていないものの集合を返す。既知の外の bit は結果に残らない。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// let flags = InstanceFlags::DEBUG.complement();
    /// assert_eq!(flags.bits(), 0xFE);
    /// ```
    pub const fn complement(self) -> Self {
        Self {
            bits: !self.bits & KNOWN,
        }
    }

    /// どちらか一方だけが持つ bit の集合を返す。既知の外の bit も bit の演算どおりに扱う。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// let flags = InstanceFlags::debugging().symmetric_difference(InstanceFlags::DEBUG);
    /// assert!(!flags.contains(InstanceFlags::DEBUG));
    /// assert!(flags.contains(InstanceFlags::VALIDATION));
    /// ```
    pub const fn symmetric_difference(self, other: Self) -> Self {
        Self {
            bits: self.bits ^ other.bits,
        }
    }

    /// `other` の旗を加える（`union` と同じ結果）。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// let mut flags = InstanceFlags::empty();
    /// flags.insert(InstanceFlags::DEBUG);
    /// assert_eq!(flags, InstanceFlags::DEBUG);
    /// ```
    pub const fn insert(&mut self, other: Self) {
        self.bits |= other.bits;
    }

    /// `other` の旗を除く（`difference` と同じ結果）。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// let mut flags = InstanceFlags::all();
    /// flags.remove(InstanceFlags::DEBUG);
    /// assert!(!flags.contains(InstanceFlags::DEBUG));
    /// ```
    pub const fn remove(&mut self, other: Self) {
        self.bits &= !other.bits;
    }

    /// `value` が真なら `other` を加え、偽なら除く。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// let mut flags = InstanceFlags::empty();
    /// flags.set(InstanceFlags::DEBUG, true);
    /// assert_eq!(flags, InstanceFlags::DEBUG);
    /// flags.set(InstanceFlags::DEBUG, false);
    /// assert!(flags.is_empty());
    /// ```
    pub const fn set(&mut self, other: Self, value: bool) {
        if value {
            self.insert(other);
        } else {
            self.remove(other);
        }
    }

    /// `other` の旗の有無を反転する（`symmetric_difference` と同じ結果）。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// let mut flags = InstanceFlags::DEBUG;
    /// flags.toggle(InstanceFlags::DEBUG);
    /// assert!(flags.is_empty());
    /// ```
    pub const fn toggle(&mut self, other: Self) {
        self.bits ^= other.bits;
    }

    /// `DEBUG`・`VALIDATION`・`VALIDATION_INDIRECT_CALL` の組を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// let flags = InstanceFlags::debugging();
    /// assert_eq!(flags.bits().count_ones(), 3);
    /// assert!(!flags.contains(InstanceFlags::GPU_BASED_VALIDATION));
    /// ```
    pub const fn debugging() -> Self {
        Self::DEBUG
            .union(Self::VALIDATION)
            .union(Self::VALIDATION_INDIRECT_CALL)
    }

    /// [`Self::debugging`] に `GPU_BASED_VALIDATION` を足した組を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// let flags = InstanceFlags::advanced_debugging();
    /// assert!(flags.contains(InstanceFlags::debugging()));
    /// assert!(flags.contains(InstanceFlags::GPU_BASED_VALIDATION));
    /// ```
    pub const fn advanced_debugging() -> Self {
        Self::debugging().union(Self::GPU_BASED_VALIDATION)
    }

    /// `GPU_BASED_VALIDATION` を含めば `VALIDATION` を足した値を返し、含まなければ `self` を返す。
    /// 元の値は書き換えない。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// let gpu = InstanceFlags::GPU_BASED_VALIDATION;
    /// assert!(gpu.effective().contains(InstanceFlags::VALIDATION));
    /// assert!(!gpu.contains(InstanceFlags::VALIDATION));
    /// assert_eq!(InstanceFlags::DEBUG.effective(), InstanceFlags::DEBUG);
    /// ```
    pub const fn effective(self) -> Self {
        if self.contains(Self::GPU_BASED_VALIDATION) {
            self.union(Self::VALIDATION)
        } else {
            self
        }
    }

    /// 既知の旗の宣言の順の表。列挙の順と名前を決める。
    const NAMED: [(&'static str, Self); 8] = [
        ("DEBUG", Self::DEBUG),
        ("VALIDATION", Self::VALIDATION),
        ("DISCARD_HAL_LABELS", Self::DISCARD_HAL_LABELS),
        (
            "ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER",
            Self::ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER,
        ),
        ("GPU_BASED_VALIDATION", Self::GPU_BASED_VALIDATION),
        ("VALIDATION_INDIRECT_CALL", Self::VALIDATION_INDIRECT_CALL),
        (
            "AUTOMATIC_TIMESTAMP_NORMALIZATION",
            Self::AUTOMATIC_TIMESTAMP_NORMALIZATION,
        ),
        ("STRICT_WEBGPU_COMPLIANCE", Self::STRICT_WEBGPU_COMPLIANCE),
    ];

    /// 持っている既知の旗を宣言の順に 1 つずつ返す。
    /// 既知の外の bit があれば、末尾にそれらをまとめた 1 つの値を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// let flags: Vec<_> = InstanceFlags::from_bits_retain(1 | (1 << 8)).iter().collect();
    /// assert_eq!(flags, [InstanceFlags::DEBUG, InstanceFlags::from_bits_retain(1 << 8)]);
    /// ```
    pub fn iter(self) -> impl Iterator<Item = Self> {
        let unknown = self.bits & !KNOWN;
        self.iter_names()
            .map(|(_, s)| s)
            .chain((unknown != 0).then(|| Self::from_bits_retain(unknown)))
    }

    /// 持っている既知の旗を宣言の順に `(名前, 旗)` として返す。
    /// 既知の外の bit は返さない。名前は [`Self::from_name`] が受ける字句。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// let names: Vec<_> = InstanceFlags::debugging().iter_names().map(|(n, _)| n).collect();
    /// assert_eq!(names, ["DEBUG", "VALIDATION", "VALIDATION_INDIRECT_CALL"]);
    /// ```
    pub fn iter_names(self) -> impl Iterator<Item = (&'static str, Self)> {
        Self::NAMED
            .into_iter()
            .filter(move |&(_, s)| self.contains(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bit_positions_are_fixed() {
        assert_eq!(InstanceFlags::DEBUG.bits(), 1 << 0);
        assert_eq!(InstanceFlags::VALIDATION.bits(), 1 << 1);
        assert_eq!(InstanceFlags::DISCARD_HAL_LABELS.bits(), 1 << 2);
        assert_eq!(
            InstanceFlags::ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER.bits(),
            1 << 3
        );
        assert_eq!(InstanceFlags::GPU_BASED_VALIDATION.bits(), 1 << 4);
        assert_eq!(InstanceFlags::VALIDATION_INDIRECT_CALL.bits(), 1 << 5);
        assert_eq!(
            InstanceFlags::AUTOMATIC_TIMESTAMP_NORMALIZATION.bits(),
            1 << 6
        );
        assert_eq!(InstanceFlags::STRICT_WEBGPU_COMPLIANCE.bits(), 1 << 7);
    }

    #[test]
    fn all_has_eight_flags() {
        assert_eq!(InstanceFlags::all().bits(), 0xFF);
        assert_eq!(InstanceFlags::all().bits().count_ones(), 8);
    }

    #[test]
    fn default_is_empty() {
        assert_eq!(InstanceFlags::default(), InstanceFlags::empty());
        assert!(InstanceFlags::default().is_empty());
    }

    #[test]
    fn from_bits_rejects_unknown_and_truncate_drops() {
        assert_eq!(InstanceFlags::from_bits(0xFF), Some(InstanceFlags::all()));
        assert_eq!(InstanceFlags::from_bits(1 << 8), None);
        assert_eq!(InstanceFlags::from_bits(1 | (1 << 31)), None);
        assert_eq!(
            InstanceFlags::from_bits_truncate(0xFFFF_FFFF),
            InstanceFlags::all()
        );
        assert_eq!(InstanceFlags::from_bits_truncate(1 << 8).bits(), 0);
    }

    #[test]
    fn debugging_contents() {
        let flags = InstanceFlags::debugging();
        assert_eq!(flags.bits().count_ones(), 3);
        assert!(flags.contains(InstanceFlags::DEBUG));
        assert!(flags.contains(InstanceFlags::VALIDATION));
        assert!(flags.contains(InstanceFlags::VALIDATION_INDIRECT_CALL));
        assert!(!flags.contains(InstanceFlags::GPU_BASED_VALIDATION));
    }

    #[test]
    fn advanced_debugging_contents() {
        assert_eq!(
            InstanceFlags::advanced_debugging(),
            InstanceFlags::debugging().union(InstanceFlags::GPU_BASED_VALIDATION)
        );
    }

    #[test]
    fn effective_adds_validation_only_with_gpu_based() {
        let gpu = InstanceFlags::GPU_BASED_VALIDATION;
        assert_eq!(gpu.effective(), gpu.union(InstanceFlags::VALIDATION));
        assert_eq!(gpu.bits(), 1 << 4);
        for flags in [
            InstanceFlags::empty(),
            InstanceFlags::DEBUG,
            InstanceFlags::VALIDATION,
        ] {
            assert_eq!(flags.effective(), flags);
        }
    }

    #[test]
    fn insert_remove_match_union_difference() {
        let base = InstanceFlags::DEBUG;
        let other = InstanceFlags::VALIDATION;
        let mut inserted = base;
        inserted.insert(other);
        assert_eq!(inserted, base.union(other));
        let mut removed = inserted;
        removed.remove(other);
        assert_eq!(removed, inserted.difference(other));
        assert_eq!(removed, base);
    }
}
