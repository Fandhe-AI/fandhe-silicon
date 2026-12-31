//! 表示の拡張の能力の鍵と、鍵ごとの問合せの答えを決める関数（TASK-2356 のポインタ）。
//!
//! 鍵は静的な定数（`FeatureId`）で、能力問合せの口（`capability` モジュール）へ渡して使う。
//! 鍵があることは、その機能を使えることを意味しない。値は問合せの結果で決まる。

use crate::capability::{
    BackendKind, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use crate::capability_table::UNLISTED_FEATURE_QUERY;
use crate::error::UnsupportedReason;

/// 提示の完了をフェンスで通知できるかを問う鍵。
pub const SURFACE_PRESENT_FENCE: FeatureId = FeatureId("cap:SURFACE_PRESENT_FENCE");

/// swapchain を作り直さずに提示モードを切り替えられるかを問う鍵。
pub const SURFACE_PRESENT_MODE_SWITCH: FeatureId = FeatureId("cap:SURFACE_PRESENT_MODE_SWITCH");

/// 提示に番号を付け、その番号の提示を待てるかを問う鍵。
pub const SURFACE_PRESENT_NUMBER_WAIT: FeatureId = FeatureId("cap:SURFACE_PRESENT_NUMBER_WAIT");

/// 準備できた最新の画像を出す FIFO の提示モードを使えるかを問う鍵。
pub const SURFACE_LATEST_READY_PRESENT: FeatureId = FeatureId("cap:SURFACE_LATEST_READY_PRESENT");

/// 更新した矩形を指定して提示できるかを問う鍵。
pub const SURFACE_DAMAGE_RECTS: FeatureId = FeatureId("cap:SURFACE_DAMAGE_RECTS");

/// 提示の画像を表示の側と共有して使えるかを問う鍵。
pub const SURFACE_SHARED_IMAGE: FeatureId = FeatureId("cap:SURFACE_SHARED_IMAGE");

/// 提示の時刻を扱えるかを問う鍵。
pub const SURFACE_PRESENT_TIMING: FeatureId = FeatureId("cap:SURFACE_PRESENT_TIMING");

/// フレームの開始の時機を調整できるかを問う鍵。
pub const SURFACE_FRAME_START_PACING: FeatureId = FeatureId("cap:SURFACE_FRAME_START_PACING");

/// 表示の低遅延のモードを使えるかを問う鍵。
pub const SURFACE_LOW_LATENCY: FeatureId = FeatureId("cap:SURFACE_LOW_LATENCY");

/// 提示の間隔を制御できるかを問う鍵。
pub const SURFACE_PRESENT_INTERVAL_CONTROL: FeatureId =
    FeatureId("cap:SURFACE_PRESENT_INTERVAL_CONTROL");

/// 複数の表示装置の提示を同期できるかを問う鍵。
pub const SURFACE_PRESENT_SYNC: FeatureId = FeatureId("cap:SURFACE_PRESENT_SYNC");

/// 排他的な全画面で表示できるかを問う鍵。
pub const SURFACE_EXCLUSIVE_FULLSCREEN: FeatureId = FeatureId("cap:SURFACE_EXCLUSIVE_FULLSCREEN");

/// ウィンドウなしの表示先を作れるかを問う鍵。
pub const SURFACE_HEADLESS: FeatureId = FeatureId("cap:SURFACE_HEADLESS");

/// ディスプレイへ直接表示できるかを問う鍵。
pub const SURFACE_DIRECT_DISPLAY: FeatureId = FeatureId("cap:SURFACE_DIRECT_DISPLAY");

/// 保護コンテンツの表示先を作れるかを問う鍵。
pub const SURFACE_PROTECTED_CONTENT: FeatureId = FeatureId("cap:SURFACE_PROTECTED_CONTENT");

/// ステレオの表示先を作れるかを問う鍵。
pub const SURFACE_STEREO: FeatureId = FeatureId("cap:SURFACE_STEREO");

/// マルチサンプルの swapchain を作れるかを問う鍵。
pub const SURFACE_MULTISAMPLED: FeatureId = FeatureId("cap:SURFACE_MULTISAMPLED");

/// 中断の間も swapchain を保てるかを問う鍵。
pub const SURFACE_SUSPEND_RETENTION: FeatureId = FeatureId("cap:SURFACE_SUSPEND_RETENTION");

/// 線形の色空間 `display p3 linear` を指定できるかを問う鍵。
pub const SURFACE_COLOR_SPACE_DISPLAY_P3_LINEAR: FeatureId =
    FeatureId("cap:SURFACE_COLOR_SPACE_DISPLAY_P3_LINEAR");

/// 線形の色空間 `rec 2020 linear` を指定できるかを問う鍵。
pub const SURFACE_COLOR_SPACE_REC2020_LINEAR: FeatureId =
    FeatureId("cap:SURFACE_COLOR_SPACE_REC2020_LINEAR");

/// 表示の拡張の能力の鍵の一覧。定数の宣言の順。
///
/// 行の無い表を引くと、どの鍵も `UNLISTED_FEATURE_QUERY` を返す。
///
/// ```
/// use fandhe_silicon_core::capability::CapabilityLevel;
/// use fandhe_silicon_core::capability_table::{
///     FeatureRow, UNLISTED_FEATURE_QUERY, query_from_table,
/// };
/// use fandhe_silicon_core::surface_extension_key::SURFACE_EXTENSION_KEYS;
///
/// static TABLE: [FeatureRow<CapabilityLevel>; 0] = [];
/// assert_eq!(SURFACE_EXTENSION_KEYS.len(), 20);
/// for key in SURFACE_EXTENSION_KEYS {
///     let q = query_from_table(&TABLE, *key, |_| panic!("not called"));
///     assert_eq!(q, UNLISTED_FEATURE_QUERY);
/// }
/// ```
pub const SURFACE_EXTENSION_KEYS: &[FeatureId] = &[
    SURFACE_PRESENT_FENCE,
    SURFACE_PRESENT_MODE_SWITCH,
    SURFACE_PRESENT_NUMBER_WAIT,
    SURFACE_LATEST_READY_PRESENT,
    SURFACE_DAMAGE_RECTS,
    SURFACE_SHARED_IMAGE,
    SURFACE_PRESENT_TIMING,
    SURFACE_FRAME_START_PACING,
    SURFACE_LOW_LATENCY,
    SURFACE_PRESENT_INTERVAL_CONTROL,
    SURFACE_PRESENT_SYNC,
    SURFACE_EXCLUSIVE_FULLSCREEN,
    SURFACE_HEADLESS,
    SURFACE_DIRECT_DISPLAY,
    SURFACE_PROTECTED_CONTENT,
    SURFACE_STEREO,
    SURFACE_MULTISAMPLED,
    SURFACE_SUSPEND_RETENTION,
    SURFACE_COLOR_SPACE_DISPLAY_P3_LINEAR,
    SURFACE_COLOR_SPACE_REC2020_LINEAR,
];

/// 鍵に対応する表示の拡張が、device で有効かどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SurfaceExtensionState {
    /// 有効。
    Enabled,
    /// 有効でない。
    NotEnabled,
    /// 有効かどうかを取得できなかった。
    Unavailable,
}

/// 資料に手段が見つからない働きの答え。
const UNDOCUMENTED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::Undocumented),
    evidence: None,
};

/// 表示の拡張の鍵の問合せの答えを決める。device にも下位の API にも触れない。
///
/// - `surface`: 同じ device の `FEATURE_SURFACE` の答え。`Unsupported` か `S0` ならそのまま返る
/// - `state`: Vulkan で、拡張の有無で決まる鍵だけが読む
/// - [`SURFACE_EXTENSION_KEYS`] に無い鍵は `UNLISTED_FEATURE_QUERY`
///
/// ```
/// use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, CapabilityQuery};
/// use fandhe_silicon_core::surface_extension_key::{
///     SURFACE_PRESENT_FENCE, SurfaceExtensionState, surface_extension_query,
/// };
///
/// let surface = CapabilityQuery {
///     level: CapabilityLevel::S2,
///     unsupported_reason: None,
///     evidence: None,
/// };
/// let answer = surface_extension_query(
///     BackendKind::Vulkan,
///     surface,
///     SurfaceExtensionState::Enabled,
///     SURFACE_PRESENT_FENCE,
/// );
/// assert_eq!(answer.level, CapabilityLevel::S2);
/// ```
#[must_use]
pub fn surface_extension_query(
    backend: BackendKind,
    surface: CapabilityQuery,
    state: SurfaceExtensionState,
    key: FeatureId,
) -> CapabilityQuery {
    if !SURFACE_EXTENSION_KEYS.contains(&key) {
        return UNLISTED_FEATURE_QUERY;
    }
    if matches!(
        surface.level,
        CapabilityLevel::Unsupported | CapabilityLevel::S0
    ) {
        return surface;
    }
    match backend {
        BackendKind::Metal => UNDOCUMENTED,
        BackendKind::Vulkan => vulkan_query(state, key),
        BackendKind::Cuda | BackendKind::Dx12Compute | BackendKind::Gl => UNLISTED_FEATURE_QUERY,
    }
}

/// Vulkan の鍵ごとの分け。名指ししない鍵は行が無い扱い。
fn vulkan_query(state: SurfaceExtensionState, key: FeatureId) -> CapabilityQuery {
    match key {
        SURFACE_PRESENT_FENCE
        | SURFACE_PRESENT_MODE_SWITCH
        | SURFACE_PRESENT_NUMBER_WAIT
        | SURFACE_DAMAGE_RECTS
        | SURFACE_LOW_LATENCY
        | SURFACE_PRESENT_SYNC
        | SURFACE_EXCLUSIVE_FULLSCREEN
        | SURFACE_HEADLESS
        | SURFACE_DIRECT_DISPLAY => extension_query(state),
        SURFACE_PROTECTED_CONTENT
        | SURFACE_STEREO
        | SURFACE_MULTISAMPLED
        | SURFACE_SUSPEND_RETENTION
        | SURFACE_COLOR_SPACE_DISPLAY_P3_LINEAR
        | SURFACE_COLOR_SPACE_REC2020_LINEAR => UNDOCUMENTED,
        _ => UNLISTED_FEATURE_QUERY,
    }
}

/// 拡張の有無で決まる答え。
fn extension_query(state: SurfaceExtensionState) -> CapabilityQuery {
    let (level, unsupported_reason, evidence) = match state {
        SurfaceExtensionState::Enabled => (
            CapabilityLevel::S2,
            None,
            Some(CapabilityEvidence::RuntimeApi),
        ),
        SurfaceExtensionState::NotEnabled => (
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::NotSupported),
            Some(CapabilityEvidence::RuntimeApi),
        ),
        SurfaceExtensionState::Unavailable => (CapabilityLevel::S0, None, None),
    };
    CapabilityQuery {
        level,
        unsupported_reason,
        evidence,
    }
}
