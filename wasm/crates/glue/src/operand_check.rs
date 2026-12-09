//! 語の列で受けた 1 件の引数の宣言・束縛・定数を復号し、core の 3 つの検査関数の判定を ID で返す export
//! （feature `operand-check` の下だけ。TASK-427 のポインタ）。判定は core の関数がし、本 module は復号と ID の写しだけを持つ。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, DType, OperandBinding, OperandConstant, OperandSpec, validate_declared_operands,
    validate_dispatch_operands, validate_operands,
};

use crate::{OK, REJECTED};

/// 定数のバイト数の上限。
const MAX_CONST_BYTES: usize = 4096;
/// 定数の中身に使う 0 の列。入力の語数に比例した確保を作らないために借用する。
static ZEROS: [u8; MAX_CONST_BYTES] = [0; MAX_CONST_BYTES];
/// core が返す検査名の前置と判定の ID の対応。
const PREFIXES: [(&str, u32); 7] = [
    ("C1:", 1),
    ("C3:", 3),
    ("C4:", 4),
    ("C5:", 5),
    ("C6:", 6),
    ("C7:", 7),
    ("C8:", 8),
];
/// 前置が表に無い違反の ID。
const UNKNOWN_JUDGMENT: u32 = 99;

/// 語の列の読み出し位置を持つ読み手。範囲外では `None` を返し、panic しない。
struct Reader<'a> {
    words: &'a [u32],
    pos: usize,
}

impl Reader<'_> {
    /// 1 語を読む。
    fn word(&mut self) -> Option<u32> {
        let w = *self.words.get(self.pos)?;
        self.pos = self.pos.checked_add(1)?;
        Some(w)
    }

    /// 下位・上位の順の 2 語を `u64` として読む。
    fn u64(&mut self) -> Option<u64> {
        let lo = self.word()?;
        let hi = self.word()?;
        Some(u64::from(lo) | (u64::from(hi) << 32))
    }

    /// 2 の補数の `u64` と同じビットの `i64` を読む。
    fn i64(&mut self) -> Option<i64> {
        Some(self.u64()?.cast_signed())
    }

    /// 件数を読み、1 件あたり `words_per_item` 語以上が残りに収まるときだけ返す。
    fn count(&mut self, words_per_item: usize) -> Option<usize> {
        let n = usize::try_from(self.word()?).ok()?;
        let remaining = self.words.len().checked_sub(self.pos)?;
        (n.checked_mul(words_per_item)? <= remaining).then_some(n)
    }

    /// 語を余さず読み切ったときだけ `Some` を返す。
    fn finish(self) -> Option<()> {
        (self.pos == self.words.len()).then_some(())
    }
}

/// 復号した宣言 1 件。
struct Decl {
    slot: u32,
    dtype: DType,
    shape: Vec<u64>,
    stride: Vec<i64>,
    alignment: u32,
}

/// 復号した入力の全体。
struct Decoded {
    max_buffer_bytes: u64,
    layout: Vec<u32>,
    decls: Vec<Decl>,
    bindings: Vec<OperandBinding>,
    capacities: Vec<Option<u64>>,
    consts: Vec<(u32, usize)>,
}

/// dtype の番号を型に読み替える。未割当の番号は `None`。
fn dtype(code: u32) -> Option<DType> {
    match code {
        0 => Some(DType::F32),
        1 => Some(DType::F16),
        2 => Some(DType::U32),
        3 => Some(DType::I32),
        4 => Some(DType::Bool),
        _ => None,
    }
}

/// 語の列を復号する。足りない・余る・値が範囲外のときは `None`。
fn decode(words: &[u32]) -> Option<Decoded> {
    let mut r = Reader { words, pos: 0 };
    let max_buffer_bytes = r.u64()?;
    let n = r.count(1)?;
    let mut layout = Vec::new();
    for _ in 0..n {
        layout.push(r.word()?);
    }
    let n = r.count(5)?;
    let mut decls = Vec::new();
    for _ in 0..n {
        let slot = r.word()?;
        let dtype = dtype(r.word()?)?;
        let dims = r.count(2)?;
        let mut shape = Vec::new();
        for _ in 0..dims {
            shape.push(r.u64()?);
        }
        let dims = r.count(2)?;
        let mut stride = Vec::new();
        for _ in 0..dims {
            stride.push(r.i64()?);
        }
        let alignment = r.word()?;
        decls.push(Decl {
            slot,
            dtype,
            shape,
            stride,
            alignment,
        });
    }
    let n = r.count(6)?;
    let mut bindings = Vec::new();
    let mut capacities = Vec::new();
    for _ in 0..n {
        let slot = r.word()?;
        let offset = r.u64()?;
        let has = r.word()?;
        let cap = r.u64()?;
        bindings.push(OperandBinding { slot, offset });
        capacities.push(match has {
            0 => None,
            1 => Some(cap),
            _ => return None,
        });
    }
    let n = r.count(2)?;
    let mut consts = Vec::new();
    for _ in 0..n {
        let slot = r.word()?;
        let len = usize::try_from(r.word()?).ok()?;
        if len > MAX_CONST_BYTES {
            return None;
        }
        consts.push((slot, len));
    }
    r.finish()?;
    Some(Decoded {
        max_buffer_bytes,
        layout,
        decls,
        bindings,
        capacities,
        consts,
    })
}

/// 検査の結果を判定の ID に写す。`Ok` は 0、前置が表にある違反はその番号、ほかは 99。
fn judgment_id(result: &Result<(), ContractError>) -> u32 {
    match result {
        Ok(()) => 0,
        Err(ContractError::InvalidArgument(m)) => PREFIXES
            .iter()
            .find(|(p, _)| m.starts_with(p))
            .map_or(UNKNOWN_JUDGMENT, |&(_, id)| id),
        Err(_) => UNKNOWN_JUDGMENT,
    }
}

/// 語の列 `words` で受けた 1 件の入力に core の 3 つの検査を当て、判定の ID を `out` に書いて 0 を返す。
///
/// `words` は、`max_buffer_bytes`（u64、下位・上位の 2 語）、配置の slot の件数と slot、
/// 宣言の件数と各宣言（slot・dtype の番号 0〜4・shape の次元数と各次元の u64・stride の次元数と各次元の i64・alignment）、
/// 束縛の件数と各束縛（slot・offset の u64・容量の有無 0 か 1・容量の u64）、
/// 定数の件数と各定数（slot・バイト数 4096 以下。中身は 0）の順に並べる。
/// `out[0]` は宣言の検査、`out[1]` は投入の検査、`out[2]` は続けて呼ぶ検査の判定で、
/// 0 は通過、1・3〜8 は違反の検査名の番号、99 は表に無い違反を表す。
/// `out` の長さが 3 でない、または `words` を復号できないときは `out` を変えずに 1 を返す。
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
pub fn operand_check_words(words: &[u32], out: &mut [u32]) -> u32 {
    let Ok(out) = <&mut [u32; 3]>::try_from(out) else {
        return REJECTED;
    };
    let Some(d) = decode(words) else {
        return REJECTED;
    };
    let specs: Vec<OperandSpec<'_>> = d
        .decls
        .iter()
        .map(|x| OperandSpec {
            slot: x.slot,
            dtype: x.dtype,
            shape: &x.shape,
            stride: &x.stride,
            alignment: x.alignment,
        })
        .collect();
    let mut consts = Vec::new();
    for &(slot, len) in &d.consts {
        let Some(bytes) = ZEROS.get(..len) else {
            return REJECTED;
        };
        consts.push(OperandConstant { slot, bytes });
    }
    let layout = BindingLayout::new(d.layout.clone());
    // 容量は束縛の slot で引く。C7 が重複した slot を先に拒否するので、C4 に届く束縛の slot は一意。
    let capacity = |b: &OperandBinding| {
        d.bindings
            .iter()
            .position(|x| x.slot == b.slot)
            .and_then(|i| d.capacities.get(i).copied().flatten())
    };
    let declared = validate_declared_operands(&specs, &layout);
    let dispatch =
        validate_dispatch_operands(&specs, &d.bindings, &consts, capacity, d.max_buffer_bytes);
    let both = validate_operands(
        &specs,
        &layout,
        &d.bindings,
        &consts,
        capacity,
        d.max_buffer_bytes,
    );
    *out = [
        judgment_id(&declared),
        judgment_id(&dispatch),
        judgment_id(&both),
    ];
    OK
}

#[cfg(test)]
mod tests {
    use super::*;

    const SENTINEL: u32 = 0xAAAA_AAAA;

    /// 宣言 1 件の試験用の入力。
    struct D {
        slot: u32,
        dtype: u32,
        shape: Vec<u64>,
        stride: Vec<i64>,
        alignment: u32,
    }

    fn push_u64(v: &mut Vec<u32>, x: u64) {
        v.push(u32::try_from(x & 0xFFFF_FFFF).unwrap());
        v.push(u32::try_from(x >> 32).unwrap());
    }

    fn len32(n: usize) -> u32 {
        u32::try_from(n).unwrap()
    }

    /// 束縛は (slot, offset, 容量)、定数は (slot, バイト数)。
    fn encode(
        max: u64,
        layout: &[u32],
        decls: &[D],
        bindings: &[(u32, u64, Option<u64>)],
        consts: &[(u32, u32)],
    ) -> Vec<u32> {
        let mut v = Vec::new();
        push_u64(&mut v, max);
        v.push(len32(layout.len()));
        v.extend_from_slice(layout);
        v.push(len32(decls.len()));
        for d in decls {
            v.push(d.slot);
            v.push(d.dtype);
            v.push(len32(d.shape.len()));
            for &s in &d.shape {
                push_u64(&mut v, s);
            }
            v.push(len32(d.stride.len()));
            for &s in &d.stride {
                push_u64(&mut v, s.cast_unsigned());
            }
            v.push(d.alignment);
        }
        v.push(len32(bindings.len()));
        for &(slot, off, cap) in bindings {
            v.push(slot);
            push_u64(&mut v, off);
            v.push(u32::from(cap.is_some()));
            push_u64(&mut v, cap.unwrap_or(0));
        }
        v.push(len32(consts.len()));
        for &(slot, n) in consts {
            v.push(slot);
            v.push(n);
        }
        v
    }

    fn decl(slot: u32, shape: &[u64], stride: &[i64], alignment: u32) -> D {
        D {
            slot,
            dtype: 0,
            shape: shape.to_vec(),
            stride: stride.to_vec(),
            alignment,
        }
    }

    /// slot 0 に f32 の 4 要素（16 バイト）を 1 件宣言し、通過する基準の入力。
    fn valid() -> Vec<u32> {
        encode(
            1 << 20,
            &[0],
            &[decl(0, &[4], &[1], 0)],
            &[(0, 0, Some(64))],
            &[],
        )
    }

    fn run(words: &[u32]) -> (u32, [u32; 3]) {
        let mut out = [SENTINEL; 3];
        let r = operand_check_words(words, &mut out);
        (r, out)
    }

    fn rejected(words: &[u32]) {
        assert_eq!(run(words), (1, [SENTINEL; 3]));
    }

    // TASK-427・BIND-56 のポインタ: 基準の入力は 3 つとも通過する。
    #[test]
    fn valid_input_passes_all_three() {
        assert_eq!(run(&valid()), (0, [0, 0, 0]));
    }

    // TASK-427・BIND-56 のポインタ: 語が途中で切れた列はどの長さでも拒否し out を変えない。
    #[test]
    fn truncated_words_are_rejected() {
        let w = encode(
            1 << 20,
            &[0, 1],
            &[decl(0, &[4], &[1], 0), decl(1, &[2], &[1], 4)],
            &[(0, 0, Some(64)), (1, 4, None)],
            &[(2, 8)],
        );
        for n in 0..w.len() {
            rejected(&w[..n]);
        }
    }

    // TASK-427・BIND-56 のポインタ: 末尾に語が余る列は拒否する。
    #[test]
    fn trailing_word_is_rejected() {
        let mut w = valid();
        w.push(0);
        rejected(&w);
    }

    // TASK-427・BIND-56 のポインタ: 未割当の dtype の番号は拒否し、0〜4 は通る。
    #[test]
    fn unknown_dtype_is_rejected() {
        for code in [5, u32::MAX] {
            let mut d = decl(0, &[4], &[1], 0);
            d.dtype = code;
            rejected(&encode(1 << 20, &[0], &[d], &[(0, 0, Some(64))], &[]));
        }
        for code in 0..5 {
            let mut d = decl(0, &[4], &[1], 0);
            d.dtype = code;
            let w = encode(1 << 20, &[0], &[d], &[(0, 0, None)], &[]);
            assert_eq!(run(&w).0, 0);
        }
    }

    // TASK-427・BIND-56 のポインタ: 容量の有無が 0・1 以外なら拒否する。
    #[test]
    fn invalid_capacity_flag_is_rejected() {
        let mut w = valid();
        // 末尾から: 定数の件数 1 語、容量 2 語、有無 1 語。
        let at = w.len() - 1 - 2 - 1;
        w[at] = 2;
        rejected(&w);
    }

    // TASK-427・BIND-56 のポインタ: 定数のバイト数は 4096 まで通り 4097 で拒否する。
    #[test]
    fn const_size_limit() {
        let mk = |n| {
            encode(
                1 << 20,
                &[0, 1],
                &[decl(0, &[4], &[1], 0), decl(1, &[4096], &[1], 0)],
                &[(0, 0, Some(64))],
                &[(1, n)],
            )
        };
        assert_eq!(run(&mk(4096)).0, 0);
        rejected(&mk(4097));
    }

    // TASK-427・BIND-56 のポインタ: 件数が残りの語数で足りない列は拒否する。
    #[test]
    fn oversized_counts_are_rejected() {
        // 配置の件数。
        rejected(&[0, 0, u32::MAX]);
        // 宣言の件数。
        rejected(&[0, 0, 0, u32::MAX]);
        // 束縛の件数。
        rejected(&[0, 0, 0, 0, u32::MAX]);
        // 定数の件数。
        rejected(&[0, 0, 0, 0, 0, u32::MAX]);
        // shape の次元数（宣言 1 件の slot・dtype の後）。
        rejected(&[0, 0, 0, 1, 0, 0, u32::MAX, 0, 0, 0, 0]);
        // stride の次元数（shape 0 次元の後）。
        rejected(&[0, 0, 0, 1, 0, 0, 0, u32::MAX, 0, 0, 0]);
    }

    // TASK-427・BIND-56 のポインタ: out の長さが 3 でなければ拒否し out を変えない。
    #[test]
    fn out_length_must_be_three() {
        let w = valid();
        for n in [0, 2, 4] {
            let mut out = vec![SENTINEL; n];
            assert_eq!(operand_check_words(&w, &mut out), 1);
            assert!(out.iter().all(|&x| x == SENTINEL));
        }
    }

    // TASK-427・BIND-56 のポインタ: 配置の件数が宣言と違うと宣言の検査と続けて呼ぶ検査が C1 になる。
    #[test]
    fn c1_layout_count_mismatch() {
        let w = encode(
            1 << 20,
            &[0, 1],
            &[decl(0, &[4], &[1], 0)],
            &[(0, 0, Some(64))],
            &[],
        );
        assert_eq!(run(&w), (0, [1, 0, 1]));
    }

    // TASK-427・BIND-56 のポインタ: shape と stride の次元数が違う入力は復号で拒否されず C3 になる。
    #[test]
    fn c3_rank_mismatch_is_decoded() {
        let w = encode(
            1 << 20,
            &[0],
            &[decl(0, &[4], &[], 0)],
            &[(0, 0, Some(64))],
            &[],
        );
        assert_eq!(run(&w).0, 0);
        assert_eq!(run(&w).1[0], 3);
        assert_eq!(run(&w).1[2], 3);
    }

    // TASK-427・BIND-56 のポインタ: 投入の検査の違反は out[1] と out[2] に同じ ID で出る。
    #[test]
    fn dispatch_violations_c4_to_c8() {
        let one =
            |d: D, b: (u32, u64, Option<u64>)| run(&encode(1 << 20, &[d.slot], &[d], &[b], &[])).1;
        // C4: 必要 16 バイトに対し容量 8。
        assert_eq!(one(decl(0, &[4], &[1], 0), (0, 0, Some(8))), [0, 4, 4]);
        // C5: alignment 16 に offset 4。
        assert_eq!(one(decl(0, &[4], &[1], 16), (0, 4, Some(64))), [0, 5, 5]);
        // C6: 定数の長さが必要バイト数と違う。
        let w = encode(
            1 << 20,
            &[0, 1],
            &[decl(0, &[4], &[1], 0), decl(1, &[4], &[1], 0)],
            &[(0, 0, Some(64))],
            &[(1, 8)],
        );
        assert_eq!(run(&w).1, [0, 6, 6]);
        // C7: 宣言に無い slot の束縛。
        assert_eq!(one(decl(0, &[4], &[1], 0), (9, 0, Some(64))), [0, 7, 7]);
        // C8: shape に 0 の次元。
        assert_eq!(one(decl(0, &[0], &[1], 0), (0, 0, Some(64))), [0, 8, 8]);
    }

    // TASK-427・BIND-56 のポインタ: u64 の上位語が効き、上限ちょうどは通り 1 バイト足りないと C8 になる。
    #[test]
    fn upper_word_and_boundary_of_max_buffer_bytes() {
        let at = |max: u64, n: u64| {
            run(&encode(
                max,
                &[0],
                &[decl(0, &[n], &[1], 0)],
                &[(0, 0, None)],
                &[],
            ))
            .1
        };
        // 必要バイト数は f32 で 4n。
        assert_eq!(at(1 << 34, 1 << 32), [0, 0, 0]);
        assert_eq!(at((1 << 34) - 1, 1 << 32), [0, 8, 8]);
        assert_eq!(at(u64::MAX, 1 << 40), [0, 0, 0]);
    }

    // TASK-427・BIND-56 のポインタ: 負の stride を読め、容量の有無 0 のときは容量の語の値に関わらず C4 を判定しない。
    #[test]
    fn negative_stride_and_absent_capacity() {
        let w = encode(
            1 << 20,
            &[0],
            &[decl(0, &[4], &[-1], 0)],
            &[(0, 0, None)],
            &[],
        );
        assert_eq!(run(&w), (0, [0, 0, 0]));
        // 有無 0 のまま容量の語に 0 を置いても陽性（容量 0 なら C4 になるはず）。
        let mut w = valid();
        let flag = w.len() - 1 - 2 - 1;
        w[flag] = 0;
        let cap = w.len() - 1 - 2;
        w[cap] = 0;
        assert_eq!(run(&w), (0, [0, 0, 0]));
    }

    // TASK-427・BIND-56 のポインタ: 判定の ID の写しは前置だけを見る。
    #[test]
    fn judgment_id_mapping() {
        let inv = |s: &str| Err(ContractError::InvalidArgument(s.to_string()));
        assert_eq!(judgment_id(&Ok(())), 0);
        for (p, id) in [
            ("C1: x", 1),
            ("C3: x", 3),
            ("C4: x", 4),
            ("C5: x", 5),
            ("C6: x", 6),
            ("C7: x", 7),
            ("C8: x", 8),
            ("C2: x", 99),
            ("C9: x", 99),
            ("C10: x", 99),
            ("x", 99),
            ("", 99),
        ] {
            assert_eq!(judgment_id(&inv(p)), id, "{p}");
        }
        assert_eq!(judgment_id(&Err(ContractError::Timeout)), 99);
        assert_eq!(judgment_id(&Err(ContractError::DeviceMismatch)), 99);
    }
}
