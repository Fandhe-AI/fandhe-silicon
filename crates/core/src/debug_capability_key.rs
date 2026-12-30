//! デバッグ向けの操作の能力の鍵の定数と一覧（TASK-1918 のポインタ）。
//!
//! 鍵は静的な定数（`FeatureId`）で、能力問合せの口（`capability` モジュール）へ渡して使う。
//! 鍵があることは、その機能を使えることを意味しない。値は問合せの結果で決まる。

use crate::capability::FeatureId;

/// 記録先や資源に付けた名前が、GPU の側の道具から見えるかを問う鍵。
pub const LABEL_DELIVERY: FeatureId = FeatureId("cap:LABEL_DELIVERY");

/// queue の投入の区間を捕捉できるかを問う鍵。
pub const CAPTURE_REGION: FeatureId = FeatureId("cap:CAPTURE_REGION");

/// device 全体の投入を捕捉できるかを問う鍵。
pub const CAPTURE_DEVICE: FeatureId = FeatureId("cap:CAPTURE_DEVICE");

/// パイプラインごとのシェーダーの検証の指定を使えるかを問う鍵。
///
/// Metal の背後実装は、device を開くときに検証を有効にした小さなパイプラインを 1 回作り、有効と読み戻せた
/// device でだけ `S2` と答える。そのためには、利用する側がプログラムの起動の前に `MTL_SHADER_VALIDATION=1` を
/// 付ける（基盤はこの変数を読まず、書かない）。指定したパイプラインにだけ効かせるには、Metal の説明のとおり
/// `MTL_SHADER_VALIDATION_DEFAULT_STATE=none` も付ける。
///
/// 使えると答える device でも、指定した作成は、検証が有効にならなければエラーを返す。
pub const PIPELINE_SHADER_VALIDATION: FeatureId = FeatureId("cap:PIPELINE_SHADER_VALIDATION");

/// デバッグ向けの操作の能力の鍵の一覧。長さは 4 で、定数の宣言の順に並ぶ。
///
/// 行の無い表を引くと、どの鍵も `UNLISTED_FEATURE_QUERY` を返す。
///
/// ```
/// use fandhe_silicon_core::capability::CapabilityLevel;
/// use fandhe_silicon_core::capability_table::{
///     FeatureRow, UNLISTED_FEATURE_QUERY, query_from_table,
/// };
/// use fandhe_silicon_core::debug_capability_key::DEBUG_CAPABILITY_KEYS;
///
/// static TABLE: [FeatureRow<CapabilityLevel>; 0] = [];
/// assert_eq!(DEBUG_CAPABILITY_KEYS.len(), 4);
/// for key in DEBUG_CAPABILITY_KEYS {
///     let q = query_from_table(&TABLE, *key, |_| panic!("not called"));
///     assert_eq!(q, UNLISTED_FEATURE_QUERY);
/// }
/// ```
pub const DEBUG_CAPABILITY_KEYS: &[FeatureId] = &[
    LABEL_DELIVERY,
    CAPTURE_REGION,
    CAPTURE_DEVICE,
    PIPELINE_SHADER_VALIDATION,
];
