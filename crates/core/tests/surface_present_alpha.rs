//! 表示モードと合成の方式の一覧の作り方と解決を、外の crate から公開のパスで全組当てる公開テスト（TASK-2320）。
//!
//! feature `graphics` の裏でだけ走る。期待値は試験の側で独立に組む。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::{
    CompositeAlphaMode, PresentMode, composite_alpha_mode_list, present_mode_list,
    resolve_composite_alpha_mode, resolve_present_mode,
};

const MODES: [PresentMode; 4] = [
    PresentMode::Fifo,
    PresentMode::FifoRelaxed,
    PresentMode::Immediate,
    PresentMode::Mailbox,
];
const ALL_MODES: [PresentMode; 6] = [
    PresentMode::Fifo,
    PresentMode::FifoRelaxed,
    PresentMode::Immediate,
    PresentMode::Mailbox,
    PresentMode::AutoVsync,
    PresentMode::AutoNoVsync,
];
const ALPHAS: [CompositeAlphaMode; 4] = [
    CompositeAlphaMode::Opaque,
    CompositeAlphaMode::PreMultiplied,
    CompositeAlphaMode::PostMultiplied,
    CompositeAlphaMode::Inherit,
];
const ALL_ALPHAS: [CompositeAlphaMode; 5] = [
    CompositeAlphaMode::Opaque,
    CompositeAlphaMode::PreMultiplied,
    CompositeAlphaMode::PostMultiplied,
    CompositeAlphaMode::Inherit,
    CompositeAlphaMode::Auto,
];

/// bit mask に当たる部分集合を配列の順で返す。
fn subset<T: Copy>(all: &[T], mask: usize) -> Vec<T> {
    all.iter()
        .enumerate()
        .filter(|(i, _)| mask & (1 << i) != 0)
        .map(|(_, &v)| v)
        .collect()
}

fn is_invalid<T>(r: &Result<T, ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(_)))
}

fn invalid_message<T: std::fmt::Debug>(r: Result<T, ContractError>) -> String {
    match r {
        Err(ContractError::InvalidArgument(m)) => m,
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

/// 入力の別の形（逆順・各値を 2 回・`Auto` を間に挟む）を作る。
fn variants<T: Copy>(base: &[T], autos: &[T]) -> Vec<Vec<T>> {
    let reversed: Vec<T> = base.iter().rev().copied().collect();
    let doubled: Vec<T> = base.iter().flat_map(|&v| [v, v]).collect();
    let mut mixed: Vec<T> = Vec::new();
    for &v in base {
        mixed.extend_from_slice(autos);
        mixed.push(v);
    }
    mixed.extend_from_slice(autos);
    vec![reversed, doubled, mixed]
}

/// 具体の値を最初に現れた順に重ねずに並べる。
fn dedup_concrete<T: Copy + PartialEq>(input: &[T], concrete: &[T]) -> Vec<T> {
    let mut out: Vec<T> = Vec::new();
    for &v in input {
        if concrete.contains(&v) && !out.contains(&v) {
            out.push(v);
        }
    }
    out
}

fn expected_present_list(input: &[PresentMode]) -> Vec<PresentMode> {
    let mut out = dedup_concrete(input, &MODES);
    if out.contains(&PresentMode::Fifo) {
        out.push(PresentMode::AutoVsync);
        out.push(PresentMode::AutoNoVsync);
    }
    out
}

fn expected_alpha_list(input: &[CompositeAlphaMode]) -> Vec<CompositeAlphaMode> {
    let mut out = dedup_concrete(input, &ALPHAS);
    if out.contains(&CompositeAlphaMode::Opaque) || out.contains(&CompositeAlphaMode::Inherit) {
        out.push(CompositeAlphaMode::Auto);
    }
    out
}

// 具体の 4 値の部分集合 16 通りの一覧が、入力の順・末尾の Auto* の条件どおりになる。
#[test]
fn present_mode_list_all_subsets() {
    let (mut with_fifo, mut without_fifo) = (0, 0);
    for mask in 0..16 {
        let input = subset(&MODES, mask);
        let list = present_mode_list(&input);
        let mut expected = input.clone();
        if input.contains(&PresentMode::Fifo) {
            with_fifo += 1;
            expected.push(PresentMode::AutoVsync);
            expected.push(PresentMode::AutoNoVsync);
        } else {
            without_fifo += 1;
            assert!(!list.contains(&PresentMode::AutoVsync));
            assert!(!list.contains(&PresentMode::AutoNoVsync));
        }
        assert_eq!(list, expected, "mask {mask}");
    }
    assert_eq!((with_fifo, without_fifo), (8, 8));
}

// 逆順・重複・Auto 混在の入力でも、最初に現れた順の重複なしの具体の値に条件つきの末尾 2 値が付く。
#[test]
fn present_mode_list_order_duplicates_and_auto() {
    let autos = [PresentMode::AutoVsync, PresentMode::AutoNoVsync];
    for mask in 0..16 {
        let base = subset(&MODES, mask);
        for input in variants(&base, &autos) {
            let list = present_mode_list(&input);
            assert_eq!(list, expected_present_list(&input), "mask {mask}");
            for auto in autos {
                assert!(list.iter().filter(|&&m| m == auto).count() <= 1);
            }
        }
    }
}

// 16 通りの一覧 x 要求 6 値の全組で、解決の結果と拒否が期待どおりになる。
#[test]
fn present_mode_resolve_all_subsets() {
    for mask in 0..16 {
        let list = present_mode_list(&subset(&MODES, mask));
        let has = |m: PresentMode| list.contains(&m);
        for requested in ALL_MODES {
            let got = resolve_present_mode(requested, &list);
            let expected: Option<PresentMode> = if !has(requested) {
                None
            } else {
                match requested {
                    PresentMode::AutoVsync => Some(if has(PresentMode::FifoRelaxed) {
                        PresentMode::FifoRelaxed
                    } else {
                        PresentMode::Fifo
                    }),
                    PresentMode::AutoNoVsync => Some(if has(PresentMode::Immediate) {
                        PresentMode::Immediate
                    } else if has(PresentMode::Mailbox) {
                        PresentMode::Mailbox
                    } else {
                        PresentMode::Fifo
                    }),
                    concrete => Some(concrete),
                }
            };
            match expected {
                Some(v) => assert_eq!(got, Ok(v), "mask {mask} {requested:?}"),
                None => assert!(is_invalid(&got), "mask {mask} {requested:?}"),
            }
        }
    }
}

// Fifo を含まない手組みの一覧では Auto* が拒否され、panic しない。
#[test]
fn present_mode_resolve_hand_built_list_without_fifo() {
    let lists: [Vec<PresentMode>; 2] = [
        vec![
            PresentMode::Immediate,
            PresentMode::AutoVsync,
            PresentMode::AutoNoVsync,
        ],
        vec![
            PresentMode::FifoRelaxed,
            PresentMode::Mailbox,
            PresentMode::AutoVsync,
            PresentMode::AutoNoVsync,
        ],
    ];
    for list in &lists {
        for auto in [PresentMode::AutoVsync, PresentMode::AutoNoVsync] {
            assert!(is_invalid(&resolve_present_mode(auto, list)), "{list:?}");
        }
    }
}

// 拒否の文が英語で、操作の名前と指定した値の名前を含む。
#[test]
fn present_mode_reject_message() {
    for mask in 0..16 {
        let list = present_mode_list(&subset(&MODES, mask));
        for requested in ALL_MODES {
            let r = resolve_present_mode(requested, &list);
            if r.is_err() {
                let m = invalid_message(r);
                assert!(m.is_ascii(), "{m}");
                assert!(m.starts_with("resolve_present_mode"), "{m}");
                assert!(m.contains(&format!("present mode {requested:?} ")), "{m}");
            }
        }
    }
    let m = invalid_message(resolve_present_mode(
        PresentMode::AutoVsync,
        &[PresentMode::Mailbox, PresentMode::AutoVsync],
    ));
    assert!(m.is_ascii() && m.contains("present mode AutoVsync "), "{m}");
}

// 既定値は表示モードが Fifo、合成の方式が Auto。
#[test]
fn defaults() {
    assert_eq!(PresentMode::default(), PresentMode::Fifo);
    assert_eq!(CompositeAlphaMode::default(), CompositeAlphaMode::Auto);
}

// 合成の方式の 16 通りで、Opaque か Inherit を含む 12 通りだけ末尾に Auto が載る。
#[test]
fn composite_alpha_mode_list_all_subsets() {
    let (mut with_auto, mut without_auto) = (0, 0);
    for mask in 0..16 {
        let input = subset(&ALPHAS, mask);
        let list = composite_alpha_mode_list(&input);
        let mut expected = input.clone();
        if input.contains(&CompositeAlphaMode::Opaque)
            || input.contains(&CompositeAlphaMode::Inherit)
        {
            with_auto += 1;
            expected.push(CompositeAlphaMode::Auto);
        } else {
            without_auto += 1;
            assert!(!list.contains(&CompositeAlphaMode::Auto));
        }
        assert_eq!(list, expected, "mask {mask}");
    }
    assert_eq!((with_auto, without_auto), (12, 4));
}

// 逆順・重複・Auto 混在の入力でも、重複なしの具体の値に条件つきの Auto が 1 つだけ付く。
#[test]
fn composite_alpha_mode_list_order_duplicates_and_auto() {
    let autos = [CompositeAlphaMode::Auto];
    for mask in 0..16 {
        let base = subset(&ALPHAS, mask);
        for input in variants(&base, &autos) {
            let list = composite_alpha_mode_list(&input);
            assert_eq!(list, expected_alpha_list(&input), "mask {mask}");
            assert!(
                list.iter()
                    .filter(|&&m| m == CompositeAlphaMode::Auto)
                    .count()
                    <= 1
            );
        }
    }
}

// 16 通りの一覧 x 要求 5 値の全組で、Auto は Opaque、無ければ Inherit に解決し、載らない一覧では拒否される。
#[test]
fn composite_alpha_mode_resolve_all_subsets() {
    for mask in 0..16 {
        let list = composite_alpha_mode_list(&subset(&ALPHAS, mask));
        let has = |m: CompositeAlphaMode| list.contains(&m);
        for requested in ALL_ALPHAS {
            let got = resolve_composite_alpha_mode(requested, &list);
            if !has(requested) {
                assert!(is_invalid(&got), "mask {mask} {requested:?}");
                continue;
            }
            let expected = match requested {
                CompositeAlphaMode::Auto => {
                    if has(CompositeAlphaMode::Opaque) {
                        CompositeAlphaMode::Opaque
                    } else {
                        CompositeAlphaMode::Inherit
                    }
                }
                concrete => concrete,
            };
            assert_eq!(got, Ok(expected), "mask {mask} {requested:?}");
            if requested == CompositeAlphaMode::Auto {
                assert!(!matches!(
                    got,
                    Ok(CompositeAlphaMode::PreMultiplied | CompositeAlphaMode::PostMultiplied)
                ));
            }
        }
    }
}

// Opaque も Inherit も無い手組みの一覧では Auto が拒否される。
#[test]
fn composite_alpha_mode_resolve_hand_built_list_without_opaque_or_inherit() {
    let lists: [Vec<CompositeAlphaMode>; 2] = [
        vec![CompositeAlphaMode::PreMultiplied, CompositeAlphaMode::Auto],
        vec![
            CompositeAlphaMode::PostMultiplied,
            CompositeAlphaMode::PreMultiplied,
            CompositeAlphaMode::Auto,
        ],
    ];
    for list in &lists {
        assert!(
            is_invalid(&resolve_composite_alpha_mode(
                CompositeAlphaMode::Auto,
                list
            )),
            "{list:?}"
        );
    }
}

// 拒否の文が英語で、操作の名前と指定した値の名前を含む。
#[test]
fn composite_alpha_mode_reject_message() {
    for mask in 0..16 {
        let list = composite_alpha_mode_list(&subset(&ALPHAS, mask));
        for requested in ALL_ALPHAS {
            let r = resolve_composite_alpha_mode(requested, &list);
            if r.is_err() {
                let m = invalid_message(r);
                assert!(m.is_ascii(), "{m}");
                assert!(m.starts_with("resolve_composite_alpha_mode"), "{m}");
                assert!(
                    m.contains(&format!("composite alpha mode {requested:?} ")),
                    "{m}"
                );
            }
        }
    }
}

// 同じ入力で 2 回呼ぶと同じ結果になり、引数の並びは変わらない。
#[test]
fn calls_are_pure() {
    for mask in 0..16 {
        let modes = subset(&MODES, mask);
        let modes_before = modes.clone();
        assert_eq!(present_mode_list(&modes), present_mode_list(&modes));
        assert_eq!(modes, modes_before);
        let list = present_mode_list(&modes);
        let list_before = list.clone();
        for requested in ALL_MODES {
            assert_eq!(
                resolve_present_mode(requested, &list),
                resolve_present_mode(requested, &list)
            );
        }
        assert_eq!(list, list_before);

        let alphas = subset(&ALPHAS, mask);
        let alphas_before = alphas.clone();
        assert_eq!(
            composite_alpha_mode_list(&alphas),
            composite_alpha_mode_list(&alphas)
        );
        assert_eq!(alphas, alphas_before);
        let alist = composite_alpha_mode_list(&alphas);
        let alist_before = alist.clone();
        for requested in ALL_ALPHAS {
            assert_eq!(
                resolve_composite_alpha_mode(requested, &alist),
                resolve_composite_alpha_mode(requested, &alist)
            );
        }
        assert_eq!(alist, alist_before);
    }
}
