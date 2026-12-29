//! DRM の並べ方（format modifier）とノード番号の問合せの結果の型（TASK-2129 のポインタ）。

/// DRM の並べ方 1 つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct DrmFormatModifier {
    /// DRM の format modifier の値。
    pub modifier: u64,
    /// その並べ方での plane の数。
    pub plane_count: u32,
}

impl DrmFormatModifier {
    /// 欄の順に値を受けて作る。値は検査しない。
    pub const fn new(modifier: u64, plane_count: u32) -> Self {
        Self {
            modifier,
            plane_count,
        }
    }
}

/// DRM のノードの device 番号。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct DrmDeviceNumber {
    /// major 番号。
    pub major: i64,
    /// minor 番号。
    pub minor: i64,
}

impl DrmDeviceNumber {
    /// 欄の順に値を受けて作る。値は検査しない。
    pub const fn new(major: i64, minor: i64) -> Self {
        Self { major, minor }
    }
}

/// device に対応する DRM のノード。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct DrmNode {
    /// primary ノードの番号。無ければ `None`。
    pub primary: Option<DrmDeviceNumber>,
    /// render ノードの番号。無ければ `None`。
    pub render: Option<DrmDeviceNumber>,
}

impl DrmNode {
    /// 欄の順に値を受けて作る。
    pub const fn new(primary: Option<DrmDeviceNumber>, render: Option<DrmDeviceNumber>) -> Self {
        Self { primary, render }
    }
}
