//! device の識別の値の型と、その値からキャッシュの保存先の名前を作る関数を置く module（TASK-1683）。
//!
//! 値の型 [`DeviceFingerprint`] は `u64` を 1 つ持つ。[`pipeline_cache_name`] は固定の接頭辞に
//! 16 桁の小文字の 16 進を続けた名前を返す。feature の条件なしで公開される。

/// 名前の先頭に付ける固定の接頭辞（21 バイト）。
const PREFIX: &str = "fandhe_silicon_cache_";

/// device の識別の値。`u64` を 1 つ持つ。
///
/// 欄は非公開で、`from_u64` と `as_u64` で出し入れする。
///
/// ```
/// use fandhe_silicon_core::device_fingerprint::DeviceFingerprint;
/// let f = DeviceFingerprint::from_u64(7);
/// assert_eq!(f.as_u64(), 7);
/// ```
///
/// 外の crate から欄で作ることは拒まれる。
///
/// ```compile_fail,E0423
/// use fandhe_silicon_core::device_fingerprint::DeviceFingerprint;
/// let _ = DeviceFingerprint(3);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DeviceFingerprint(u64);

impl DeviceFingerprint {
    /// `u64` の値から作る。失敗しない。
    #[must_use]
    pub const fn from_u64(value: u64) -> Self {
        Self(value)
    }

    /// 持っている `u64` の値を返す。
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

/// 識別の値からキャッシュの保存先の名前を作る。
///
/// 戻りは固定の接頭辞 `fandhe_silicon_cache_` に、値を 0 で埋めた 16 桁の小文字の 16 進を続けた
/// 37 バイトの文字列。文字は英小文字・数字・`_` だけ。同じ値には同じ名前を返し、
/// 違う値には違う名前を返す。失敗も panic もせず、状態を持たない。
///
/// ```
/// use fandhe_silicon_core::device_fingerprint::{DeviceFingerprint, pipeline_cache_name};
/// let name = pipeline_cache_name(DeviceFingerprint::from_u64(0x0123_4567_89ab_cdef));
/// assert_eq!(name, "fandhe_silicon_cache_0123456789abcdef");
/// ```
#[must_use]
pub fn pipeline_cache_name(fingerprint: DeviceFingerprint) -> String {
    format!("{PREFIX}{:016x}", fingerprint.as_u64())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 接頭辞は 21 バイトで、英小文字・数字・`_` だけでできている。
    #[test]
    fn prefix_is_fixed_ascii() {
        assert_eq!(PREFIX.len(), 21);
        assert!(
            PREFIX
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        );
    }
}
