//! 上の層の adapter（`lib.rs` から `pub use` される）。
//!
//! `&dyn Adapter` を借用で包み、各関数は契約の同名の操作をちょうど 1 回呼んで、値のまま返す。
//! adapter の選択と device の作成は持たない。

use fandhe_silicon_core::adapter::AdapterInfo;
use fandhe_silicon_core::capability::{
    CapabilityLevel, CapabilityQuery, FeatureId, KeyList, LimitsTable,
};
use fandhe_silicon_core::instance::Adapter;
use fandhe_silicon_core::limit_value::LimitValueQuery;
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::TextureFormatFeatures;
use fandhe_silicon_core::value_key::ValueKey;

/// 契約の `Adapter` を借用で包み、device を作る前の能力・上限・情報の問合せを返す。持つのは `&dyn Adapter` だけ。
///
/// `Box<dyn Adapter>` は `&*boxed` で渡す。feature `sync-request` の `&dyn SyncAdapter` もそのまま渡せる。
///
/// ```
/// use fandhe_silicon_core::adapter::{AdapterInfo, InfoValue};
/// use fandhe_silicon_core::instance::Adapter;
/// use fandhe_silicon_upper::UpperAdapter;
///
/// fn known_name(adapter: &dyn Adapter) -> Option<&str> {
///     let info: &AdapterInfo = UpperAdapter::new(adapter).info();
///     match &info.name {
///         InfoValue::Known(name) => Some(name),
///         _ => None,
///     }
/// }
/// ```
pub struct UpperAdapter<'a> {
    adapter: &'a dyn Adapter,
}

impl<'a> UpperAdapter<'a> {
    /// `adapter` を借用で包む。契約の操作は呼ばない。
    pub fn new(adapter: &'a dyn Adapter) -> Self {
        Self { adapter }
    }

    /// 契約の `info()` を 1 回呼び、返った借用をそのまま返す。借用は、包んだ adapter が生きる間使える。
    ///
    /// 値の無い欄は、契約が入れた `InfoValue::Unavailable`・`InfoValue::ReadFailed` のまま返る。
    pub fn info(&self) -> &'a AdapterInfo {
        self.adapter.info()
    }

    /// 契約の `query(feature)` を 1 回呼び、段階を値のまま返す。
    ///
    /// `S0` と `Unsupported` は別の値のまま返る。
    pub fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.adapter.query(feature)
    }

    /// 契約の `query_ex(feature)` を 1 回呼び、段階・理由・根拠を値のまま返す。
    pub fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.adapter.query_ex(feature)
    }

    /// 契約の `query_list(list)` を 1 回呼び、鍵と値の組の列を値のまま返す。
    pub fn query_list(&self, list: KeyList) -> Vec<(FeatureId, CapabilityQuery)> {
        self.adapter.query_list(list)
    }

    /// 契約の `texture_format_features(format)` を 1 回呼び、値のまま返す。
    pub fn texture_format_features(&self, format: TextureFormat) -> TextureFormatFeatures {
        self.adapter.texture_format_features(format)
    }

    /// 契約の `limits()` を 1 回呼び、返った借用をそのまま返す。借用は、包んだ adapter が生きる間使える。
    pub fn limits(&self) -> &'a LimitsTable {
        self.adapter.limits()
    }

    /// 契約の `query_value(key)` を 1 回呼び、値のまま返す。`limits()` の値では補わない。
    pub fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        self.adapter.query_value(key)
    }
}
