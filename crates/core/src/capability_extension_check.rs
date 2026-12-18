//! 行の無い能力の鍵を問合せの口へ流して検査する試験用の関数（`test-support` の裏。TASK-2496 のポインタ）。
//!
//! 鍵ごとに `query`・`query_ex`・`query_entries` を 1 回ずつ呼び、行の無い鍵の値であることを確かめる。
//! 製品の経路からは使わない。`crate::fault` は参照しない（`test-support` だけの組でもビルドされるため）。

use crate::capability::{Capabilities, CapabilityLevel, CapabilityQuery, FeatureId};
use crate::capability_table::UNLISTED_FEATURE_QUERY;

/// 行の無い鍵の検査に外れた 1 件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowlessCapabilityKey {
    /// 検査した鍵。
    pub key: FeatureId,
    /// `query` が返した段階。
    pub level: CapabilityLevel,
    /// `query_ex` が返した値。
    pub query: CapabilityQuery,
}

/// `keys` の各鍵で、`query_ex` と `query_entries(key).key_query()` が `UNLISTED_FEATURE_QUERY`、
/// `query` が `Unsupported`、`entries()` が空であることを確かめる。
///
/// 外れた鍵（理由が `NoApi` の値も外れ）は、渡された順に全部集める。
///
/// ```
/// use fandhe_silicon_core::capability_extension_check::check_rowless_capability_keys;
/// use fandhe_silicon_core::capability_extension_key::CAPABILITY_ENTRY_KEYS;
/// use fandhe_silicon_core::capability_rule::CapabilityTable;
/// use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
///
/// let ok = CapabilityTable::new().with_default(UNLISTED_FEATURE_QUERY);
/// assert_eq!(check_rowless_capability_keys(&ok, CAPABILITY_ENTRY_KEYS), Ok(()));
/// let bad = CapabilityTable::new();
/// let err = check_rowless_capability_keys(&bad, CAPABILITY_ENTRY_KEYS).unwrap_err();
/// let got: Vec<_> = err.iter().map(|r| r.key).collect();
/// assert_eq!(got, CAPABILITY_ENTRY_KEYS);
/// ```
pub fn check_rowless_capability_keys<D: Capabilities + ?Sized>(
    device: &D,
    keys: &[FeatureId],
) -> Result<(), Vec<RowlessCapabilityKey>> {
    let mut misses = Vec::new();
    for &key in keys {
        let level = device.query(key);
        let query = device.query_ex(key);
        let entries = device.query_entries(key);
        let ok = query == UNLISTED_FEATURE_QUERY
            && level == CapabilityLevel::Unsupported
            && entries.key_query() == UNLISTED_FEATURE_QUERY
            && entries.entries().is_empty();
        if !ok {
            misses.push(RowlessCapabilityKey { key, level, query });
        }
    }
    if misses.is_empty() {
        Ok(())
    } else {
        Err(misses)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::LimitsTable;
    use crate::capability_entries::{
        CapabilityElement, CapabilityEntries, CapabilityEntry, NumericType,
    };
    use crate::capability_extension_key::CAPABILITY_ENTRY_KEYS;
    use std::cell::Cell;

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    /// 理由の無い `Unsupported` を返し、`query_ex` の呼ばれた回数を数える。
    struct Bare(Cell<u32>);

    impl Capabilities for Bare {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::Unsupported
        }
        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
        fn query_ex(&self, _: FeatureId) -> CapabilityQuery {
            self.0.set(self.0.get() + 1);
            CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: None,
                evidence: None,
            }
        }
    }

    #[test]
    fn default_query_entries_calls_query_ex_once_and_fails_closed() {
        let dev = Bare(Cell::new(0));
        let v = dev.query_entries(CAPABILITY_ENTRY_KEYS[0]);
        assert_eq!(dev.0.get(), 1);
        assert_eq!(v, CapabilityEntries::capture_failed());
    }

    /// `query`・`query_ex` は行の無い値で、`query_entries` だけを差し替えられる内側。
    struct EntriesOnly(CapabilityEntries);

    impl Capabilities for EntriesOnly {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::Unsupported
        }
        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
        fn query_ex(&self, _: FeatureId) -> CapabilityQuery {
            UNLISTED_FEATURE_QUERY
        }
        fn query_entries(&self, _: FeatureId) -> CapabilityEntries {
            self.0.clone()
        }
    }

    fn misses_with(entries: CapabilityEntries) -> usize {
        let dev = EntriesOnly(entries);
        check_rowless_capability_keys(&dev, CAPABILITY_ENTRY_KEYS)
            .err()
            .map_or(0, |v| v.len())
    }

    #[test]
    fn only_query_entries_mismatch_is_reported() {
        let n = CAPABILITY_ENTRY_KEYS.len();
        let rowless = CapabilityEntries::new(UNLISTED_FEATURE_QUERY, Vec::new()).unwrap();
        assert_eq!(misses_with(rowless), 0);
        // 鍵の単位の値が行の無い値でない。
        assert_eq!(misses_with(CapabilityEntries::capture_failed()), n);
        // 鍵の単位の値が行の無い値でなく、要素もある。
        let element = CapabilityElement::Numeric {
            numeric: NumericType::Float32,
            usage: None,
        };
        let open = CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: None,
        };
        let with_row = CapabilityEntries::new(
            open,
            vec![CapabilityEntry {
                element,
                query: open,
            }],
        )
        .unwrap();
        assert_eq!(misses_with(with_row), n);
    }
}
