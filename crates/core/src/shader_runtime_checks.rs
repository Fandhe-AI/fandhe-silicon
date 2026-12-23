//! WGSL から作る生成物に入れる実行時の検査の指定（TASK-1684 のポインタ）。
//!
//! `ShaderRuntimeChecks` は、範囲の検査とループの打ち切りの 2 つの有無を持つ値。既定は 2 つともありで、
//! `PipelineInput::WgslWithOptions` の `WgslOptions` が運ぶ。`PipelineInput::Wgsl` は 2 つともありの指定と同じ意味。
//!
//! 範囲の検査なしの意味: 束縛した範囲を超えるアクセスの、読み取りの値と書き込みの行き先は決めない（未定義の値）。
//! ただし、束縛した範囲の外へは届かない。この種類を受ける背後実装は、それを生成物の中で保つ。保てない背後実装は
//! 受けずに `ContractError::Unsupported` を返す。
//!
//! ループの打ち切りの意味: 終わらないループがあっても範囲の検査が消えないことだけを言う。ループが時間内に終わることは
//! 約束せず、同じプロセスで走らせた終わらないループを止める仕組みも持たない。打ち切りなしの指定は、どの背後実装も
//! 受けない。
//!
//! feature の条件なしで公開される。

use crate::error::ContractError;

/// 実行時の検査の指定。外の crate は `checked()` から `with_*` で作る。
///
/// ```
/// use fandhe_silicon_core::shader_runtime_checks::ShaderRuntimeChecks;
///
/// const CHECKED: ShaderRuntimeChecks = ShaderRuntimeChecks::checked();
/// assert!(CHECKED.bounds_checks() && CHECKED.loop_bounding());
/// assert_eq!(ShaderRuntimeChecks::default(), CHECKED);
/// assert!(!CHECKED.with_bounds_checks(false).bounds_checks());
/// ```
///
/// 外の crate からの構造体式は拒まれる。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::shader_runtime_checks::ShaderRuntimeChecks;
/// let _ = ShaderRuntimeChecks { bounds_checks: false, loop_bounding: true };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct ShaderRuntimeChecks {
    bounds_checks: bool,
    loop_bounding: bool,
}

impl ShaderRuntimeChecks {
    /// 2 つともありの指定。
    #[must_use]
    pub const fn checked() -> Self {
        Self {
            bounds_checks: true,
            loop_bounding: true,
        }
    }

    /// 範囲の検査の有無を置き換えた値を返す。
    #[must_use]
    pub const fn with_bounds_checks(mut self, on: bool) -> Self {
        self.bounds_checks = on;
        self
    }

    /// ループの打ち切りの有無を置き換えた値を返す。`false` の指定は、パイプラインの作成が断る。
    #[must_use]
    pub const fn with_loop_bounding(mut self, on: bool) -> Self {
        self.loop_bounding = on;
        self
    }

    /// 範囲の検査があるか。`CacheKey` の `bounds_checked` に入れる値。
    #[must_use]
    pub const fn bounds_checks(self) -> bool {
        self.bounds_checks
    }

    /// ループの打ち切りがあるか。
    #[must_use]
    pub const fn loop_bounding(self) -> bool {
        self.loop_bounding
    }
}

impl Default for ShaderRuntimeChecks {
    fn default() -> Self {
        Self::checked()
    }
}

/// `PipelineInput::WgslWithOptions` が運ぶ選択。
///
/// ```
/// use fandhe_silicon_core::shader_runtime_checks::{ShaderRuntimeChecks, WgslOptions};
///
/// assert_eq!(WgslOptions::new().runtime_checks, ShaderRuntimeChecks::checked());
/// let checks = ShaderRuntimeChecks::checked().with_bounds_checks(false);
/// let options = WgslOptions::new().with_runtime_checks(checks);
/// assert_eq!(options.runtime_checks, checks);
/// ```
///
/// 外の crate からの構造体式は拒まれる。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::shader_runtime_checks::{ShaderRuntimeChecks, WgslOptions};
/// let _ = WgslOptions { runtime_checks: ShaderRuntimeChecks::checked() };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub struct WgslOptions {
    /// 実行時の検査の指定。
    pub runtime_checks: ShaderRuntimeChecks,
}

impl WgslOptions {
    /// 既定の選択（検査は 2 つともあり）。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            runtime_checks: ShaderRuntimeChecks::checked(),
        }
    }

    /// 実行時の検査の指定を置き換えた値を返す。
    #[must_use]
    pub const fn with_runtime_checks(mut self, runtime_checks: ShaderRuntimeChecks) -> Self {
        self.runtime_checks = runtime_checks;
        self
    }
}

/// どの背後実装も受けない選択を拒む。`WgslWithOptions` を受ける背後実装が、変換と下位の API の前に呼ぶ。
///
/// ループの打ち切りなしは `InvalidCombination`。
#[doc(hidden)]
pub fn __backend_check_wgsl_options(options: &WgslOptions) -> Result<(), ContractError> {
    if options.runtime_checks.loop_bounding() {
        Ok(())
    } else {
        Err(ContractError::InvalidCombination(
            "loop bounding cannot be disabled for WGSL input".to_string(),
        ))
    }
}
