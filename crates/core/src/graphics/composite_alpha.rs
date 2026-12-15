//! 合成の方式の型と、設定できる値の一覧を作って照らす純粋関数の置き場（TASK-2320）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 状態を持たない。

use crate::error::ContractError;

/// 合成の方式。
///
/// 値の数字は公開しない。既定値は `Auto`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum CompositeAlphaMode {
    /// 一覧の `Opaque` に解決し、無ければ `Inherit` に解決する値。既定値。
    #[default]
    Auto,
    /// 具体の値。
    Opaque,
    /// 具体の値。
    PreMultiplied,
    /// 具体の値。
    PostMultiplied,
    /// 具体の値。
    Inherit,
}

/// 具体の値かどうか。
fn is_concrete(mode: CompositeAlphaMode) -> bool {
    !matches!(mode, CompositeAlphaMode::Auto)
}

/// 報告された具体の値から、設定できる値の一覧を作る。
///
/// `reported` の `Auto` は無視する。具体の値は重複を除いて最初に現れた順を保つ。
/// 結果に `Opaque` か `Inherit` があるときだけ、末尾に `Auto` を 1 つ足す。引数は変えない。
///
/// ```
/// use fandhe_silicon_core::graphics::{CompositeAlphaMode, composite_alpha_mode_list};
///
/// let list = composite_alpha_mode_list(&[
///     CompositeAlphaMode::PostMultiplied,
///     CompositeAlphaMode::Inherit,
///     CompositeAlphaMode::PostMultiplied,
///     CompositeAlphaMode::Auto,
/// ]);
/// assert_eq!(
///     list,
///     [
///         CompositeAlphaMode::PostMultiplied,
///         CompositeAlphaMode::Inherit,
///         CompositeAlphaMode::Auto,
///     ]
/// );
/// assert_eq!(
///     composite_alpha_mode_list(&[CompositeAlphaMode::PreMultiplied]),
///     [CompositeAlphaMode::PreMultiplied]
/// );
/// ```
pub fn composite_alpha_mode_list(reported: &[CompositeAlphaMode]) -> Vec<CompositeAlphaMode> {
    let mut out: Vec<CompositeAlphaMode> = Vec::with_capacity(reported.len().min(4) + 1);
    for &mode in reported {
        if is_concrete(mode) && !out.contains(&mode) {
            out.push(mode);
        }
    }
    if out.contains(&CompositeAlphaMode::Opaque) || out.contains(&CompositeAlphaMode::Inherit) {
        out.push(CompositeAlphaMode::Auto);
    }
    out
}

/// 要求された合成の方式を一覧で照らし、具体の値に解決する。
///
/// 照らす順は次のとおり。
/// 1. `requested` が `list` に無ければ拒む（`Auto` も同じ）。
/// 2. 具体の値はそのまま返す。
/// 3. `Auto` は `list` に `Opaque` があればそれ、無ければ `Inherit`。どちらも無ければ拒む。
///
/// 引数は変えない。panic しない。
///
/// # Errors
///
/// `requested` が `list` に無いとき、または `Auto` を解決するのに要る `Opaque`・`Inherit` が
/// `list` のどちらにも無いとき、`ContractError::InvalidArgument`
/// （英語の文に操作の名前・指定した値・一覧を載せる）。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::{
///     CompositeAlphaMode, composite_alpha_mode_list, resolve_composite_alpha_mode,
/// };
///
/// let list = composite_alpha_mode_list(&[CompositeAlphaMode::Inherit, CompositeAlphaMode::Opaque]);
/// assert_eq!(
///     resolve_composite_alpha_mode(CompositeAlphaMode::Auto, &list),
///     Ok(CompositeAlphaMode::Opaque)
/// );
/// let list = composite_alpha_mode_list(&[CompositeAlphaMode::Inherit]);
/// assert_eq!(
///     resolve_composite_alpha_mode(CompositeAlphaMode::Auto, &list),
///     Ok(CompositeAlphaMode::Inherit)
/// );
/// assert!(matches!(
///     resolve_composite_alpha_mode(CompositeAlphaMode::PreMultiplied, &list),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// let list = composite_alpha_mode_list(&[
///     CompositeAlphaMode::PreMultiplied,
///     CompositeAlphaMode::PostMultiplied,
/// ]);
/// assert!(matches!(
///     resolve_composite_alpha_mode(CompositeAlphaMode::Auto, &list),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// ```
pub fn resolve_composite_alpha_mode(
    requested: CompositeAlphaMode,
    list: &[CompositeAlphaMode],
) -> Result<CompositeAlphaMode, ContractError> {
    if !list.contains(&requested) {
        return Err(ContractError::InvalidArgument(format!(
            "resolve_composite_alpha_mode: composite alpha mode {requested:?} is not in the supported list {list:?}"
        )));
    }
    if is_concrete(requested) {
        return Ok(requested);
    }
    if list.contains(&CompositeAlphaMode::Opaque) {
        Ok(CompositeAlphaMode::Opaque)
    } else if list.contains(&CompositeAlphaMode::Inherit) {
        Ok(CompositeAlphaMode::Inherit)
    } else {
        Err(ContractError::InvalidArgument(format!(
            "resolve_composite_alpha_mode: composite alpha mode {requested:?} cannot be resolved because neither Opaque nor Inherit is in the supported list {list:?}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use CompositeAlphaMode::*;

    fn invalid(r: Result<CompositeAlphaMode, ContractError>) -> bool {
        matches!(r, Err(ContractError::InvalidArgument(_)))
    }

    #[test]
    fn variant_count_and_concreteness() {
        // `_` の腕を置かないので、値を足すと型検査で落ちる。
        let all = [Auto, Opaque, PreMultiplied, PostMultiplied, Inherit];
        assert_eq!(all.len(), 5);
        for mode in all {
            let expected = match mode {
                Auto => false,
                Opaque | PreMultiplied | PostMultiplied | Inherit => true,
            };
            assert_eq!(is_concrete(mode), expected);
        }
    }

    #[test]
    fn default_is_auto() {
        assert_eq!(CompositeAlphaMode::default(), Auto);
    }

    #[test]
    fn auto_prefers_opaque_then_inherit() {
        let both = composite_alpha_mode_list(&[Inherit, Opaque]);
        assert_eq!(resolve_composite_alpha_mode(Auto, &both), Ok(Opaque));
        let inherit = composite_alpha_mode_list(&[Inherit, PreMultiplied]);
        assert_eq!(resolve_composite_alpha_mode(Auto, &inherit), Ok(Inherit));
    }

    #[test]
    fn concrete_value_returned_as_is() {
        let list = composite_alpha_mode_list(&[Opaque, PostMultiplied]);
        assert_eq!(
            resolve_composite_alpha_mode(PostMultiplied, &list),
            Ok(PostMultiplied)
        );
    }

    #[test]
    fn rejected_when_not_in_list() {
        assert!(invalid(resolve_composite_alpha_mode(Auto, &[Opaque])));
        assert!(invalid(resolve_composite_alpha_mode(Inherit, &[])));
    }

    #[test]
    fn list_without_opaque_or_inherit_has_no_auto() {
        let list = composite_alpha_mode_list(&[PreMultiplied, PostMultiplied]);
        assert_eq!(list, [PreMultiplied, PostMultiplied]);
        assert!(invalid(resolve_composite_alpha_mode(Auto, &list)));
        assert!(composite_alpha_mode_list(&[]).is_empty());
    }

    #[test]
    fn auto_rejected_when_list_has_neither() {
        let list = [PreMultiplied, Auto];
        assert!(invalid(resolve_composite_alpha_mode(Auto, &list)));
    }

    #[test]
    fn list_ignores_reported_auto_and_appends_once() {
        let list = composite_alpha_mode_list(&[Auto, Opaque, Auto, Inherit, Opaque]);
        assert_eq!(list, [Opaque, Inherit, Auto]);
    }
}
