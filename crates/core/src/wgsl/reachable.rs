//! 入口点から届く宣言の集合（TASK-1622）。
//!
//! 名前解決の参照をたどる（`override` の初期値の先はたどらない）。再帰を使わず、範囲外の添字は無視するので panic しない。
//! crate の中だけで使う。

use super::ast::Declaration;
use super::check::{CheckedModule, OverrideIndex};

/// `start` から届く宣言の添字（`start` を含む）。昇順で重複なし。`start` が範囲外なら空。
pub(super) fn reachable_declarations(module: &CheckedModule, start: u32) -> Vec<u32> {
    let (unit, _, resolution) = module.parts();
    let mut seen = vec![false; unit.declarations.len()];
    let mut found = Vec::new();
    let mut pending = vec![start];
    while let Some(number) = pending.pop() {
        let Some(mark) = usize::try_from(number)
            .ok()
            .and_then(|i| seen.get_mut(i))
            .filter(|mark| !**mark)
        else {
            continue;
        };
        *mark = true;
        found.push(number);
        // override の初期値の参照先は、値を渡した override では要らない。
        // 未指定の override の推移的な解決は resolve_overrides の側が行うので、ここでは先をたどらない。
        if matches!(
            usize::try_from(number)
                .ok()
                .and_then(|i| unit.declarations.get(i)),
            Some(Declaration::Override(_))
        ) {
            continue;
        }
        pending.extend_from_slice(resolution.references(number));
    }
    found.sort_unstable();
    found
}

/// `declarations`（昇順の宣言の添字）に入る `override` の番号。昇順で重複なし。
pub(super) fn overrides_in(module: &CheckedModule, declarations: &[u32]) -> Vec<OverrideIndex> {
    let (unit, _, _) = module.parts();
    unit.declarations
        .iter()
        .zip(0u32..)
        .filter(|(d, _)| matches!(d, Declaration::Override(_)))
        .zip(module.overrides())
        .filter(|((_, number), _)| declarations.binary_search(number).is_ok())
        .map(|(_, info)| info.index())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wgsl::check_source;

    fn module(source: &str) -> CheckedModule {
        check_source(source).unwrap_or_else(|e| panic!("{source}: {e}"))
    }

    /// 最後の関数 `e` から届く宣言と `override` の番号。
    fn run(source: &str) -> (Vec<u32>, Vec<u32>) {
        let m = module(source);
        let last = u32::try_from(m.parts().0.declarations.len() - 1).unwrap();
        let decls = reachable_declarations(&m, last);
        let ov = overrides_in(&m, &decls).iter().map(|o| o.get()).collect();
        (decls, ov)
    }

    // TASK-1622: workgroup_size の引数だけで使う override が入る。
    #[test]
    fn workgroup_size_argument() {
        let (d, o) = run(
            "override n: u32 = 1;\noverride u: u32 = 1;\n@compute @workgroup_size(n) fn e() {}",
        );
        assert_eq!(d, vec![0, 2]);
        assert_eq!(o, vec![0]);
    }

    // TASK-1622: const を経由した式の両方が入る。
    #[test]
    fn const_and_override_in_expression() {
        let (d, o) = run(
            "const k = 2u;\noverride n: u32 = 1;\n@compute @workgroup_size(k, n + 1) fn e() {}",
        );
        assert_eq!(d, vec![0, 1, 2]);
        assert_eq!(o, vec![0]);
    }

    // TASK-1622: 関数の呼び出しの先で使う override が入る。
    #[test]
    fn through_calls() {
        let (d, o) = run(
            "override n: u32 = 1;\nfn g() -> u32 { return n; }\nfn f() -> u32 { return g(); }\n@compute @workgroup_size(1) fn e() { _ = f(); }",
        );
        assert_eq!(d, vec![0, 1, 2, 3]);
        assert_eq!(o, vec![0]);
    }

    // TASK-1622: workgroup 変数の配列の個数（直接・別名ごし）。
    #[test]
    fn workgroup_array_count() {
        let (_, o) = run(
            "override n: u32 = 1;\nvar<workgroup> a: array<u32, n>;\n@compute @workgroup_size(1) fn e() { _ = a[0]; }",
        );
        assert_eq!(o, vec![0]);
        let (_, o) = run(
            "override n: u32 = 1;\nalias T = array<u32, n>;\nvar<workgroup> a: T;\n@compute @workgroup_size(1) fn e() { _ = a[0]; }",
        );
        assert_eq!(o, vec![0]);
    }

    // TASK-1622: private 変数の初期値は使う場合だけ入る。
    #[test]
    fn private_initializer() {
        let head = "override n: u32 = 1;\nvar<private> p: u32 = n;\n";
        let (_, o) = run(&format!(
            "{head}@compute @workgroup_size(1) fn e() {{ _ = p; }}"
        ));
        assert_eq!(o, vec![0]);
        let (_, o) = run(&format!("{head}@compute @workgroup_size(1) fn e() {{}}"));
        assert!(o.is_empty());
    }

    // TASK-1622: override の初期値の参照先は集合に入れない（解決は resolve_overrides に委ねる）。
    #[test]
    fn override_default_not_followed() {
        let (_, o) = run(
            "override b: u32 = 1;\noverride a: u32 = b;\n@compute @workgroup_size(a) fn e() {}",
        );
        assert_eq!(o, vec![1]);
    }

    // TASK-1622: 関数内の同名のローカルは隠す。
    #[test]
    fn shadowed_by_local() {
        let (_, o) =
            run("override n: u32 = 1;\n@compute @workgroup_size(1) fn e() { let n = 1u; _ = n; }");
        assert!(o.is_empty());
    }

    // TASK-1622: 宣言の順が逆でも昇順で重複しない。
    #[test]
    fn sorted_and_unique() {
        let (d, o) = run(
            "override b: u32 = 1;\nfn f() -> u32 { return b; }\noverride a: u32 = 1;\n@compute @workgroup_size(a) fn e() { _ = f() + b; }",
        );
        assert_eq!(d, vec![0, 1, 2, 3]);
        assert_eq!(o, vec![0, 1]);
    }

    // TASK-1622: 呼び出しの連鎖が深くてもあふれない。
    #[test]
    fn deep_call_chain() {
        let mut s = String::from("override n: u32 = 1;\nfn f0() -> u32 { return n; }\n");
        for i in 1..125 {
            s.push_str(&format!("fn f{i}() -> u32 {{ return f{}(); }}\n", i - 1));
        }
        s.push_str("@compute @workgroup_size(1) fn e() { _ = f124(); }");
        let (d, o) = run(&s);
        assert_eq!(d.len(), 127);
        assert_eq!(o, vec![0]);
    }

    // TASK-1622: 範囲外の開始は空。
    #[test]
    fn out_of_range_start() {
        let m = module("@compute @workgroup_size(1) fn e() {}");
        assert!(reachable_declarations(&m, 1).is_empty());
        assert!(reachable_declarations(&m, u32::MAX).is_empty());
    }
}
