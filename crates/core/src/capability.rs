//! 能力問合せの型。
//!
//! 背後実装の種類・機能の識別子・能力の段階・判定の根拠・問合せの結果・問合せのトレイトを置く。
//! `error` モジュールの `ContractError` もこれらを参照する。
//! 定義の持ち主は TASK-136（ポインタ）。上限の表 `LimitsTable` と `Capabilities::limits()` もここに置く（TASK-157。ポインタ）。
//! 形式ごとの能力の値を返す操作 `texture_format_features` も `Capabilities` にある（TASK-2566。ポインタ）。
//! 鍵ごとの表を返す操作 `query_entries` も `Capabilities` にある（TASK-2496。ポインタ）。
//! 鍵の一覧の識別 `KeyList` と一覧の問合せ `query_list` もここに置く（TASK-179。ポインタ）。
//! 背後実装（下-1）が値を作り、上・下-2 が受け取って比べる。

use crate::capability_entries::CapabilityEntries;
use crate::capability_table::UNLISTED_FEATURE_QUERY;
use crate::cuda_tile::{TileEntry, TileEntryKind};
use crate::downlevel_key::DOWNLEVEL_QUERY_KEYS;
use crate::error::UnsupportedReason;
use crate::feature_key::FEATURE_QUERY_KEYS;
use crate::instance_flags::InstanceFlags;
use crate::limit_key::LIMIT_QUERY_KEYS;
use crate::limit_value::{LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY};
use crate::texture_format::TextureFormat;
use crate::texture_format_features::{TextureFormatFeatures, format_key};
use crate::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
use crate::value_key::ValueKey;

/// WebGPU の device を取り出す口に当たる行の鍵（DEV-35。ポインタ）。
///
/// この鍵に `WEBGPU_PORT_UNSUPPORTED` を求める規則を、`check_webgpu_ports` が確かめる。
pub const WEBGPU_DEVICE_PORT: FeatureId = FeatureId("webgpu-device-port");

/// WebGPU のハンドルからテクスチャを作る口に当たる行の鍵（DEV-36。ポインタ）。
///
/// 扱いは `WEBGPU_DEVICE_PORT` と同じ。
pub const WEBGPU_HANDLE_PORT: FeatureId = FeatureId("webgpu-handle-port");

/// WebGPU の 2 つの口の鍵に返す値。段階は `Unsupported`、理由は `NoApi`、根拠は無し。
///
/// 2 つの鍵の `query_ex` にこの値を、`query` に同じ段階を求める規則を、`check_webgpu_ports` が確かめる。
pub const WEBGPU_PORT_UNSUPPORTED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NoApi),
    evidence: None,
};

/// 背後実装の種類。`ContractError` のフィールドで、どの背後実装の失敗かを示す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BackendKind {
    /// Metal。
    Metal,
    /// Vulkan。
    Vulkan,
    /// CUDA。
    Cuda,
    /// DX12 の compute。
    Dx12Compute,
    /// GL と GLES（1 つの値で表す）。
    Gl,
}

/// 機能の識別子。静的な名前で機能を指す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FeatureId(pub &'static str);

/// 能力の段階。`S0` と `Unsupported` は別の値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CapabilityLevel {
    /// 段階 S0。
    S0,
    /// 段階 S1。
    S1,
    /// 段階 S2。
    S2,
    /// 段階 S3。
    S3,
    /// 段階 S4。
    S4,
    /// 段階 S5。
    S5,
    /// 段階 S6。
    S6,
    /// 非対応。
    Unsupported,
}

/// 能力の判定の根拠の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CapabilityEvidence {
    /// 実行時の API の問合せ。
    RuntimeApi,
    /// ベンダーごとの静的な表。
    StaticVendorTable,
    /// 試しのコンパイル。
    ProbeCompile,
    /// 実装の台帳。
    ImplementationLedger,
    /// 実機の記録。
    FieldRecord,
    /// 性能の比較。
    PerformanceComparison,
}

/// 能力問合せの結果。段階に、非対応の理由と根拠を添える。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapabilityQuery {
    /// 能力の段階。
    pub level: CapabilityLevel,
    /// 非対応の理由。分からなければ `None`。
    pub unsupported_reason: Option<UnsupportedReason>,
    /// 判定の根拠。分からなければ `None`。
    pub evidence: Option<CapabilityEvidence>,
}

/// 上限の表。バッファの大きさ・dispatch の次元・テクスチャの大きさの 3 項目を持つ（TASK-157。ポインタ）。
///
/// 背後実装が値を作り、`Capabilities::limits()` で上・下-2 へ渡す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LimitsTable {
    /// バッファ 1 本の大きさの上限（バイト）。
    pub max_buffer_bytes: u64,
    /// dispatch の各次元の上限。
    pub max_dispatch_dims: [u32; 3],
    /// テクスチャの 1 辺の大きさの上限。
    pub max_texture_size: u32,
}

/// 共通の crate が持つ問合せの鍵の一覧の識別。`Capabilities::query_list` が受ける（TASK-179。ポインタ）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum KeyList {
    /// `feature_key::FEATURE_QUERY_KEYS`。
    Features,
    /// `downlevel_key::DOWNLEVEL_QUERY_KEYS`。
    Downlevel,
    /// `limit_key::LIMIT_QUERY_KEYS`。
    Limits,
    /// `texture_format_key::TEXTURE_FORMAT_QUERY_KEYS`。
    TextureFormats,
}

impl KeyList {
    /// 識別が指す鍵の一覧を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::capability::KeyList;
    /// use fandhe_silicon_core::downlevel_key::DOWNLEVEL_QUERY_KEYS;
    ///
    /// assert_eq!(KeyList::Downlevel.keys(), DOWNLEVEL_QUERY_KEYS);
    /// ```
    pub fn keys(self) -> &'static [FeatureId] {
        match self {
            KeyList::Features => FEATURE_QUERY_KEYS,
            KeyList::Downlevel => DOWNLEVEL_QUERY_KEYS,
            KeyList::Limits => LIMIT_QUERY_KEYS,
            KeyList::TextureFormats => TEXTURE_FORMAT_QUERY_KEYS,
        }
    }
}

/// 能力問合せの口。背後実装が実装し、上・下-2 が呼ぶ。
///
/// `limits()` は必須の操作で、既定の実装は無い（TASK-157。ポインタ）。
pub trait Capabilities {
    /// 機能の能力の段階を返す。
    fn query(&self, feature: FeatureId) -> CapabilityLevel;

    /// 上限の表を返す。
    fn limits(&self) -> &LimitsTable;

    /// 段階に理由と根拠を添えて返す。既定の実装は理由・根拠なしで `query` の値を返す。
    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        CapabilityQuery {
            level: self.query(feature),
            unsupported_reason: None,
            evidence: None,
        }
    }

    /// 鍵の一覧の順に、鍵とその鍵の `query_ex` の値の組を返す。`S0`・`Unsupported` の鍵も含める。
    ///
    /// 既定の実装は一覧の鍵ごとに `query_ex` を 1 回ずつ呼ぶ。
    fn query_list(&self, list: KeyList) -> Vec<(FeatureId, CapabilityQuery)> {
        list.keys()
            .iter()
            .map(|&key| (key, self.query_ex(key)))
            .collect()
    }

    /// 操作の種類・スコープ・順序の組の能力の値を返す。
    ///
    /// 既定の実装は組を見ず、`UNLISTED_FEATURE_QUERY` と同じ値（`Unsupported`・`UnknownFeature`・根拠なし）を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
    /// use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
    /// use fandhe_silicon_core::compute_extension::{
    ///     MemoryOrder, MemoryScope, SyncCombination, SyncOperation,
    /// };
    ///
    /// static LIMITS: LimitsTable = LimitsTable {
    ///     max_buffer_bytes: 0,
    ///     max_dispatch_dims: [0, 0, 0],
    ///     max_texture_size: 0,
    /// };
    /// struct Dev;
    /// impl Capabilities for Dev {
    ///     fn query(&self, _: FeatureId) -> CapabilityLevel {
    ///         CapabilityLevel::Unsupported
    ///     }
    ///     fn limits(&self) -> &LimitsTable {
    ///         &LIMITS
    ///     }
    /// }
    ///
    /// let combination = SyncCombination {
    ///     operation: SyncOperation::Barrier,
    ///     scope: MemoryScope::Workgroup,
    ///     order: MemoryOrder::AcqRel,
    /// };
    /// assert_eq!(Dev.query_sync_combination(combination), UNLISTED_FEATURE_QUERY);
    /// ```
    fn query_sync_combination(
        &self,
        _combination: crate::compute_extension::SyncCombination,
    ) -> CapabilityQuery {
        UNLISTED_FEATURE_QUERY
    }

    /// 形式ごとの能力の値を返す。形式の単位は、その形式の `texformat:` の鍵の `query_ex` の値と同じ。
    ///
    /// 既定の実装は `query_ex` を 1 回だけ呼び、要素を持たない値を返す。
    /// `query_ex` の値が共通の規則に外れるときは、形式の単位が `S0` の値を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::capability::{
    ///     Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
    /// };
    /// use fandhe_silicon_core::error::UnsupportedReason;
    /// use fandhe_silicon_core::texture_format::TextureFormat;
    /// use fandhe_silicon_core::texture_format_features::TextureFormatFeature;
    ///
    /// static LIMITS: LimitsTable = LimitsTable {
    ///     max_buffer_bytes: 0,
    ///     max_dispatch_dims: [0, 0, 0],
    ///     max_texture_size: 0,
    /// };
    /// const ROW: CapabilityQuery = CapabilityQuery {
    ///     level: CapabilityLevel::Unsupported,
    ///     unsupported_reason: Some(UnsupportedReason::NotSupported),
    ///     evidence: None,
    /// };
    /// struct Dev;
    /// impl Capabilities for Dev {
    ///     fn query(&self, _: FeatureId) -> CapabilityLevel {
    ///         CapabilityLevel::Unsupported
    ///     }
    ///     fn limits(&self) -> &LimitsTable {
    ///         &LIMITS
    ///     }
    ///     fn query_ex(&self, _: FeatureId) -> CapabilityQuery {
    ///         ROW
    ///     }
    /// }
    ///
    /// let v = Dev.texture_format_features(TextureFormat::Rgba8Unorm);
    /// assert_eq!(v.format_query(), ROW);
    /// assert_eq!(v.feature(TextureFormatFeature::Filterable), ROW);
    /// ```
    fn texture_format_features(&self, format: TextureFormat) -> TextureFormatFeatures {
        let unit = match format_key(format) {
            Some(key) => self.query_ex(key),
            None => UNLISTED_FEATURE_QUERY,
        };
        match TextureFormatFeatures::new(unit, &[]) {
            Ok(v) => v,
            Err(_) => TextureFormatFeatures::capture_failed(),
        }
    }

    /// 鍵ごとの表を返す。既定の実装は `query_ex(key)` を 1 回だけ呼び、その値を鍵の単位にした、要素の空の表を返す。
    ///
    /// 鍵の単位の値が規則に外れるときは、鍵の単位が `S0` の値（`CapabilityEntries::capture_failed`）になる。
    /// 鍵の単位の値は、個々の要素が使えることを表さない。
    ///
    /// ```
    /// use fandhe_silicon_core::capability::{
    ///     Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
    /// };
    /// use fandhe_silicon_core::capability_extension_key::CAPABILITY_ENTRY_KEYS;
    /// use fandhe_silicon_core::error::UnsupportedReason;
    ///
    /// static LIMITS: LimitsTable = LimitsTable {
    ///     max_buffer_bytes: 0,
    ///     max_dispatch_dims: [0, 0, 0],
    ///     max_texture_size: 0,
    /// };
    /// const ROW: CapabilityQuery = CapabilityQuery {
    ///     level: CapabilityLevel::Unsupported,
    ///     unsupported_reason: Some(UnsupportedReason::NotSupported),
    ///     evidence: None,
    /// };
    /// struct Dev;
    /// impl Capabilities for Dev {
    ///     fn query(&self, _: FeatureId) -> CapabilityLevel {
    ///         CapabilityLevel::Unsupported
    ///     }
    ///     fn limits(&self) -> &LimitsTable {
    ///         &LIMITS
    ///     }
    ///     fn query_ex(&self, _: FeatureId) -> CapabilityQuery {
    ///         ROW
    ///     }
    /// }
    ///
    /// let v = Dev.query_entries(CAPABILITY_ENTRY_KEYS[0]);
    /// assert_eq!(v.key_query(), ROW);
    /// assert!(v.entries().is_empty());
    /// ```
    fn query_entries(&self, key: FeatureId) -> CapabilityEntries {
        match CapabilityEntries::new(self.query_ex(key), Vec::new()) {
            Ok(v) => v,
            Err(_) => CapabilityEntries::capture_failed(),
        }
    }

    /// 値の鍵の値を、段階・理由・根拠と値の組で返す。
    /// 既定の実装は `UNLISTED_LIMIT_VALUE_QUERY` を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::capability::{
    ///     Capabilities, CapabilityLevel, FeatureId, LimitsTable,
    /// };
    /// use fandhe_silicon_core::limit_value::{UNLISTED_LIMIT_VALUE_QUERY, XLIMIT_SIMD_WIDTH};
    ///
    /// static LIMITS: LimitsTable = LimitsTable {
    ///     max_buffer_bytes: 0,
    ///     max_dispatch_dims: [0, 0, 0],
    ///     max_texture_size: 0,
    /// };
    /// struct Dev;
    /// impl Capabilities for Dev {
    ///     fn query(&self, _: FeatureId) -> CapabilityLevel {
    ///         CapabilityLevel::Unsupported
    ///     }
    ///     fn limits(&self) -> &LimitsTable {
    ///         &LIMITS
    ///     }
    /// }
    ///
    /// assert_eq!(Dev.query_value(XLIMIT_SIMD_WIDTH), UNLISTED_LIMIT_VALUE_QUERY);
    /// ```
    fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        let _ = key;
        UNLISTED_LIMIT_VALUE_QUERY
    }

    /// CUDA Tile の成果物を受け付ける入口の有無を、入口の種類ごとに 1 行で返す（TASK-1717）。
    ///
    /// 既定の実装は `TileEntryKind::ALL` の順に、どの種類も入口が無い行（`TileEntry::without_entry`）を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::capability::{
    ///     Capabilities, CapabilityLevel, FeatureId, LimitsTable,
    /// };
    /// use fandhe_silicon_core::cuda_tile::{TileEntry, TileEntryKind};
    ///
    /// static LIMITS: LimitsTable = LimitsTable {
    ///     max_buffer_bytes: 0,
    ///     max_dispatch_dims: [0, 0, 0],
    ///     max_texture_size: 0,
    /// };
    /// struct Dev;
    /// impl Capabilities for Dev {
    ///     fn query(&self, _: FeatureId) -> CapabilityLevel {
    ///         CapabilityLevel::Unsupported
    ///     }
    ///     fn limits(&self) -> &LimitsTable {
    ///         &LIMITS
    ///     }
    /// }
    ///
    /// let rows = Dev.tile_entries();
    /// assert_eq!(rows.len(), TileEntryKind::ALL.len());
    /// assert_eq!(rows[0], TileEntry::without_entry(TileEntryKind::TileIr));
    /// ```
    fn tile_entries(&self) -> Vec<TileEntry> {
        TileEntryKind::ALL
            .iter()
            .map(|&kind| TileEntry::without_entry(kind))
            .collect()
    }

    /// instance の旗のうち、立てたときの約束を満たせるものの集合を返す（TASK-1393）。
    ///
    /// 値は、記述子に立てた旗に依らない。
    /// 集合に無い旗は、約束を満たせると答えていない旗で、立てたときの動きはこの値から決まらない。
    ///
    /// 既定の実装は空の集合を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::capability::{
    ///     Capabilities, CapabilityLevel, FeatureId, LimitsTable,
    /// };
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    ///
    /// static LIMITS: LimitsTable = LimitsTable {
    ///     max_buffer_bytes: 0,
    ///     max_dispatch_dims: [0, 0, 0],
    ///     max_texture_size: 0,
    /// };
    /// struct Plain;
    /// impl Capabilities for Plain {
    ///     fn query(&self, _: FeatureId) -> CapabilityLevel {
    ///         CapabilityLevel::Unsupported
    ///     }
    ///     fn limits(&self) -> &LimitsTable {
    ///         &LIMITS
    ///     }
    /// }
    /// assert!(Plain.instance_flags_supported().is_empty());
    /// ```
    fn instance_flags_supported(&self) -> InstanceFlags {
        InstanceFlags::empty()
    }
}

/// テクスチャを作る操作の行の能力の問合せの鍵（DEV-153。ポインタ）。
pub const API_DEVICE_CREATE_TEXTURE: FeatureId =
    FeatureId("api:wgpu/src/api/device.rs:create_texture:294");

/// サンプラーを作る操作の行の能力の問合せの鍵（DEV-154。ポインタ）。
pub const API_DEVICE_CREATE_SAMPLER: FeatureId =
    FeatureId("api:wgpu/src/api/device.rs:create_sampler:489");

/// 束縛の組を作る操作の行の能力の問合せの鍵（TASK-152 のポインタ）。
pub const API_DEVICE_CREATE_BIND_GROUP: FeatureId =
    FeatureId("api:wgpu/src/api/device.rs:create_bind_group:232");

/// 束縛の組の配置を作る操作の行の能力の問合せの鍵（TASK-152 のポインタ）。
pub const API_DEVICE_CREATE_BIND_GROUP_LAYOUT: FeatureId =
    FeatureId("api:wgpu/src/api/device.rs:create_bind_group_layout:239");

/// パイプラインの配置を作る操作の行の能力の問合せの鍵（TASK-152 のポインタ）。
pub const API_DEVICE_CREATE_PIPELINE_LAYOUT: FeatureId =
    FeatureId("api:wgpu/src/api/device.rs:create_pipeline_layout:249");

/// device を利用者の具体型へ戻す口に当たる行の能力の問合せの鍵（TASK-2929。ポインタ）。
///
/// この鍵に `CUSTOM_PORT_AVAILABLE` を求める規則を、`check_custom_ports` が確かめる。鍵の一覧には入れない。
pub const API_DEVICE_AS_CUSTOM: FeatureId = FeatureId("api:wgpu/src/api/device.rs:as_custom:40");

/// 利用者の device を包む口に当たる行の能力の問合せの鍵（TASK-2929。ポインタ）。
///
/// 扱いは `API_DEVICE_AS_CUSTOM` と同じ。
pub const API_DEVICE_FROM_CUSTOM: FeatureId =
    FeatureId("api:wgpu/src/api/device.rs:from_custom:46");

/// 描画パイプラインを利用者の具体型へ戻す口に当たる行の能力の問合せの鍵（TASK-867。ポインタ）。
///
/// この鍵に `CUSTOM_PORT_AVAILABLE` を求める規則を、`check_render_custom_ports` が確かめる。鍵の一覧には入れない。
pub const API_RENDER_PIPELINE_AS_CUSTOM: FeatureId =
    FeatureId("api:wgpu/src/api/render_pipeline.rs:as_custom:34");

/// 描画パスを利用者の具体型へ戻す口に当たる行の能力の問合せの鍵（TASK-867。ポインタ）。
///
/// 扱いは `API_RENDER_PIPELINE_AS_CUSTOM` と同じ。
pub const API_RENDER_PASS_AS_CUSTOM: FeatureId =
    FeatureId("api:wgpu/src/api/render_pass.rs:as_custom:410");

/// 束縛の組を利用者の具体型へ戻す口に当たる行の能力の問合せの鍵（TASK-430。ポインタ）。
///
/// 口は無い。この鍵に `NATIVE_PORT_NO_API` を求める規則を、`check_binding_custom_ports` が確かめる。鍵の一覧には入れない。
pub const API_BIND_GROUP_AS_CUSTOM: FeatureId =
    FeatureId("api:wgpu/src/api/bind_group.rs:as_custom:23");

/// 束縛の組の配置を利用者の具体型へ戻す口に当たる行の能力の問合せの鍵（TASK-430。ポインタ）。
///
/// 扱いは `API_BIND_GROUP_AS_CUSTOM` と同じ。
pub const API_BIND_GROUP_LAYOUT_AS_CUSTOM: FeatureId =
    FeatureId("api:wgpu/src/api/bind_group_layout.rs:as_custom:26");

/// パイプラインの配置を利用者の具体型へ戻す口に当たる行の能力の問合せの鍵（TASK-430。ポインタ）。
///
/// 扱いは `API_BIND_GROUP_AS_CUSTOM` と同じ。
pub const API_PIPELINE_LAYOUT_AS_CUSTOM: FeatureId =
    FeatureId("api:wgpu/src/api/pipeline_layout.rs:as_custom:21");

/// adapter を利用者の具体型へ戻す口に当たる行の能力の問合せの鍵（TASK-2929。ポインタ）。
///
/// この鍵に `CUSTOM_PORT_AVAILABLE` を求める規則を、`check_instance_custom_ports` が確かめる。鍵の一覧には入れない。
pub const API_ADAPTER_AS_CUSTOM: FeatureId = FeatureId("api:wgpu/src/api/adapter.rs:as_custom:141");

/// 利用者の adapter を包む口に当たる行の能力の問合せの鍵（TASK-2929。ポインタ）。
///
/// 扱いは `API_ADAPTER_AS_CUSTOM` と同じ。
pub const API_ADAPTER_FROM_CUSTOM: FeatureId =
    FeatureId("api:wgpu/src/api/adapter.rs:from_custom:147");

/// instance を利用者の具体型へ戻す口に当たる行の能力の問合せの鍵（TASK-2929。ポインタ）。
///
/// 扱いは `API_ADAPTER_AS_CUSTOM` と同じ。
pub const API_INSTANCE_AS_CUSTOM: FeatureId =
    FeatureId("api:wgpu/src/api/instance.rs:as_custom:440");

/// 利用者の instance を包む口に当たる行の能力の問合せの鍵（TASK-2929。ポインタ）。
///
/// 扱いは `API_ADAPTER_AS_CUSTOM` と同じ。
pub const API_INSTANCE_FROM_CUSTOM: FeatureId =
    FeatureId("api:wgpu/src/api/instance.rs:from_custom:432");

/// WGSL の言語機能の名前を尋ねる口に当たる行の能力の問合せの鍵（TASK-153 のポインタ）。
///
/// 口は `Device::wgsl_language_features`。どの背後実装の device も `CUSTOM_PORT_AVAILABLE` を返す。鍵の一覧には入れない。
pub const API_INSTANCE_WGSL_LANGUAGE_FEATURES: FeatureId =
    FeatureId("api:wgpu/src/api/instance.rs:wgsl_language_features:136");

/// core の値から instance を作る口に当たる行の能力の問合せの鍵（TASK-2929。ポインタ）。
///
/// この鍵に `CORE_PORT_UNSUPPORTED` を求める規則を、`check_custom_ports` が確かめる。鍵の一覧には入れない。
pub const API_INSTANCE_FROM_CORE: FeatureId =
    FeatureId("api:wgpu/src/api/instance.rs:from_core:419");

/// 作ったパイプラインの中身を利用者に見せる口に当たる行の能力の問合せの鍵（TASK-542。ポインタ）。鍵の一覧には入れない。
pub const API_SHADER_MODULE_AS_CUSTOM: FeatureId =
    FeatureId("api:wgpu/src/api/shader_module.rs:as_custom:31");

/// パイプラインのキャッシュの中身を利用者に見せる口に当たる行の能力の問合せの鍵（TASK-542。ポインタ）。鍵の一覧には入れない。
pub const API_PIPELINE_CACHE_AS_CUSTOM: FeatureId =
    FeatureId("api:wgpu/src/api/pipeline_cache.rs:as_custom:93");

/// device の 2 つの custom の鍵に返す値。段階は `S2`、理由は無し、根拠は `RuntimeApi`。
///
/// 2 つの鍵の `query_ex` にこの値を、`query` に同じ段階を求める規則を、`check_custom_ports` が確かめる。
/// 描画パイプラインと描画パスの 2 つの鍵にも同じ値を求め、`check_render_custom_ports` が確かめる。
pub const CUSTOM_PORT_AVAILABLE: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S2,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::RuntimeApi),
};

/// `API_INSTANCE_FROM_CORE` に返す値。段階は `Unsupported`、理由は `NoApi`、根拠は無し。
///
/// `query_ex` にこの値を、`query` に同じ段階を求める規則を、`check_custom_ports` が確かめる。
pub const CORE_PORT_UNSUPPORTED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NoApi),
    evidence: None,
};

/// instance を HAL の値から作る口に当たる行の能力の問合せの鍵（TASK-198。ポインタ）。
///
/// この鍵に値を求める規則を、`check_native_ports` が確かめる。鍵の一覧には入れない。
pub const API_INSTANCE_FROM_HAL: FeatureId = FeatureId("api:wgpu/src/api/instance.rs:from_hal:335");

/// instance から HAL の値を取り出す口に当たる行の能力の問合せの鍵（TASK-198。ポインタ）。
///
/// 扱いは `API_INSTANCE_FROM_HAL` と同じ。
pub const API_INSTANCE_AS_HAL: FeatureId = FeatureId("api:wgpu/src/api/instance.rs:as_hal:372");

/// device から HAL の値を取り出す口に当たる行の能力の問合せの鍵（TASK-198。ポインタ）。
///
/// 扱いは `API_INSTANCE_FROM_HAL` と同じ。
pub const API_DEVICE_AS_HAL: FeatureId = FeatureId("api:wgpu/src/api/device.rs:as_hal:668");

/// HAL のテクスチャを取り込む口に当たる行の能力の問合せの鍵（TASK-198。ポインタ）。
///
/// 扱いは `API_INSTANCE_FROM_HAL` と同じ。
pub const API_DEVICE_CREATE_TEXTURE_FROM_HAL: FeatureId =
    FeatureId("api:wgpu/src/api/device.rs:create_texture_from_hal:341");

/// HAL のバッファを取り込む口に当たる行の能力の問合せの鍵（TASK-198。ポインタ）。
///
/// 扱いは `API_INSTANCE_FROM_HAL` と同じ。
pub const API_DEVICE_CREATE_BUFFER_FROM_HAL: FeatureId =
    FeatureId("api:wgpu/src/api/device.rs:create_buffer_from_hal:463");

/// ネイティブの物を受け渡す口が使える行の値。段階は `S2`、理由は無し、根拠は `RuntimeApi`。
pub const NATIVE_PORT_AVAILABLE: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S2,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::RuntimeApi),
};

/// 口が無い行の値。段階は `Unsupported`、理由は `NoApi`、根拠は無し。
pub const NATIVE_PORT_NO_API: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NoApi),
    evidence: None,
};

/// 口がビルドに含まれない行の値。段階は `Unsupported`、理由は `NotSupported`、根拠は無し。
pub const NATIVE_PORT_NOT_BUILT: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NotSupported),
    evidence: None,
};
