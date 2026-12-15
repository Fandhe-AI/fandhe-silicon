//! 表示モードの型と、設定できる値の一覧を作って照らす純粋関数の置き場（TASK-2320）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 状態を持たない。

use crate::error::ContractError;

/// 表示モード。
///
/// 値の数字は公開しない。既定値は `Fifo`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum PresentMode {
    /// 一覧の `FifoRelaxed` に解決し、無ければ `Fifo` に解決する値。
    AutoVsync,
    /// `Immediate` に解決し、無ければ `Mailbox`、それも無ければ `Fifo` に解決する値。
    AutoNoVsync,
    /// 具体の値で、既定値。一覧の作り方の入力に含まれるとき、一覧の末尾に 2 つの `Auto*` が載る。
    #[default]
    Fifo,
    /// 具体の値。
    FifoRelaxed,
    /// 具体の値。
    Immediate,
    /// 具体の値。
    Mailbox,
}

/// 具体の値かどうか。
fn is_concrete(mode: PresentMode) -> bool {
    !matches!(mode, PresentMode::AutoVsync | PresentMode::AutoNoVsync)
}

/// 報告された具体の値から、設定できる値の一覧を作る。
///
/// `reported` の `AutoVsync`・`AutoNoVsync` は無視する。具体の値は重複を除いて最初に現れた順を保つ。
/// 結果に `Fifo` があるときだけ、末尾に `AutoVsync`・`AutoNoVsync` をこの順で足す。引数は変えない。
///
/// ```
/// use fandhe_silicon_core::graphics::{PresentMode, present_mode_list};
///
/// let list = present_mode_list(&[
///     PresentMode::Mailbox,
///     PresentMode::Fifo,
///     PresentMode::Mailbox,
///     PresentMode::AutoVsync,
/// ]);
/// assert_eq!(
///     list,
///     [
///         PresentMode::Mailbox,
///         PresentMode::Fifo,
///         PresentMode::AutoVsync,
///         PresentMode::AutoNoVsync,
///     ]
/// );
/// assert_eq!(
///     present_mode_list(&[PresentMode::Immediate]),
///     [PresentMode::Immediate]
/// );
/// ```
pub fn present_mode_list(reported: &[PresentMode]) -> Vec<PresentMode> {
    let mut out: Vec<PresentMode> = Vec::with_capacity(reported.len().min(4) + 2);
    for &mode in reported {
        if is_concrete(mode) && !out.contains(&mode) {
            out.push(mode);
        }
    }
    if out.contains(&PresentMode::Fifo) {
        out.push(PresentMode::AutoVsync);
        out.push(PresentMode::AutoNoVsync);
    }
    out
}

/// 要求された表示モードを一覧で照らし、具体の値に解決する。
///
/// 照らす順は次のとおり。
/// 1. `requested` が `list` に無ければ拒む（`Auto*` も同じ）。
/// 2. 具体の値はそのまま返す。
/// 3. `list` に `Fifo` が無いのに `Auto*` を解決する場合は拒む。
/// 4. `AutoVsync` は `FifoRelaxed`、無ければ `Fifo`。`AutoNoVsync` は `Immediate`、無ければ `Mailbox`、無ければ `Fifo`。
///
/// 引数は変えない。panic しない。
///
/// # Errors
///
/// `requested` が `list` に無いとき、または `Auto*` を解決するのに要る `Fifo` が `list` に無いとき、
/// `ContractError::InvalidArgument`（英語の文に操作の名前・指定した値・一覧を載せる）。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::{PresentMode, present_mode_list, resolve_present_mode};
///
/// let list = present_mode_list(&[PresentMode::Fifo, PresentMode::Mailbox]);
/// assert_eq!(
///     resolve_present_mode(PresentMode::AutoNoVsync, &list),
///     Ok(PresentMode::Mailbox)
/// );
/// assert_eq!(
///     resolve_present_mode(PresentMode::AutoVsync, &list),
///     Ok(PresentMode::Fifo)
/// );
/// assert!(matches!(
///     resolve_present_mode(PresentMode::Immediate, &list),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// ```
pub fn resolve_present_mode(
    requested: PresentMode,
    list: &[PresentMode],
) -> Result<PresentMode, ContractError> {
    let reject = || {
        ContractError::InvalidArgument(format!(
            "resolve_present_mode: present mode {requested:?} is not in the supported list {list:?}"
        ))
    };
    if !list.contains(&requested) {
        return Err(reject());
    }
    if is_concrete(requested) {
        return Ok(requested);
    }
    if !list.contains(&PresentMode::Fifo) {
        return Err(ContractError::InvalidArgument(format!(
            "resolve_present_mode: present mode {requested:?} cannot be resolved because Fifo is not in the supported list {list:?}"
        )));
    }
    let has = |m: PresentMode| list.contains(&m);
    let resolved = match requested {
        PresentMode::AutoVsync if has(PresentMode::FifoRelaxed) => PresentMode::FifoRelaxed,
        PresentMode::AutoNoVsync if has(PresentMode::Immediate) => PresentMode::Immediate,
        PresentMode::AutoNoVsync if has(PresentMode::Mailbox) => PresentMode::Mailbox,
        _ => PresentMode::Fifo,
    };
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;

    use PresentMode::*;

    fn invalid(r: Result<PresentMode, ContractError>) -> bool {
        matches!(r, Err(ContractError::InvalidArgument(_)))
    }

    #[test]
    fn auto_vsync_prefers_fifo_relaxed_then_fifo() {
        let with = present_mode_list(&[Fifo, FifoRelaxed]);
        assert_eq!(resolve_present_mode(AutoVsync, &with), Ok(FifoRelaxed));
        let without = present_mode_list(&[Fifo, Immediate]);
        assert_eq!(resolve_present_mode(AutoVsync, &without), Ok(Fifo));
    }

    #[test]
    fn auto_no_vsync_prefers_immediate_then_mailbox_then_fifo() {
        let all = present_mode_list(&[Fifo, Mailbox, Immediate]);
        assert_eq!(resolve_present_mode(AutoNoVsync, &all), Ok(Immediate));
        let mailbox = present_mode_list(&[Fifo, Mailbox]);
        assert_eq!(resolve_present_mode(AutoNoVsync, &mailbox), Ok(Mailbox));
        let only_fifo = present_mode_list(&[Fifo]);
        assert_eq!(resolve_present_mode(AutoNoVsync, &only_fifo), Ok(Fifo));
    }

    #[test]
    fn concrete_value_returned_as_is() {
        let list = present_mode_list(&[Fifo, Immediate]);
        assert_eq!(resolve_present_mode(Immediate, &list), Ok(Immediate));
    }

    #[test]
    fn auto_rejected_when_list_has_no_fifo() {
        // Fifo が無い一覧に Auto* を手で含めても拒む。
        let list = [Immediate, AutoVsync, AutoNoVsync];
        assert!(invalid(resolve_present_mode(AutoVsync, &list)));
        assert!(invalid(resolve_present_mode(AutoNoVsync, &list)));
    }

    #[test]
    fn auto_rejected_when_not_in_list() {
        assert!(invalid(resolve_present_mode(AutoVsync, &[Fifo])));
        assert!(invalid(resolve_present_mode(Mailbox, &[])));
    }

    #[test]
    fn list_without_fifo_has_no_auto() {
        assert_eq!(
            present_mode_list(&[Mailbox, Immediate]),
            [Mailbox, Immediate]
        );
        assert!(present_mode_list(&[]).is_empty());
    }

    #[test]
    fn list_ignores_reported_auto_and_appends_once() {
        let list = present_mode_list(&[AutoNoVsync, Fifo, AutoVsync, AutoNoVsync]);
        assert_eq!(list, [Fifo, AutoVsync, AutoNoVsync]);
    }

    #[test]
    fn default_is_fifo() {
        assert_eq!(PresentMode::default(), PresentMode::Fifo);
    }
}
