//! run ごとの記録を JSON の文字列にするための小さな部品（標準ライブラリだけ）。
//!
//! `record` から呼ばれる。文字列は必ず [`push_string`] を通し、出力は ASCII だけにする。
//! 数は 10 進のままで、指数表記・NaN・無限大を出さない。

use crate::stats::MAX_EXACT_NS;
use std::fmt::Write;

/// JSON の文字列リテラル（引用符つき）を断片ごとに `sink` へ渡す。エスケープの規則の唯一の置き場。
///
/// [`push_string`]（`String` への追記）と、`measure-clock-resolution` の `Write` への直接の書き出しが
/// 共有する。確保しない（`\uXXXX` は 6 バイトの配列で組む）。`sink` が失敗したらそこで止めて返す。
///
/// `"`・`\`・`\n`・`\r`・`\t` は短い形、ASCII の非制御文字はそのまま、それ以外（制御文字・DEL・非 ASCII）は
/// UTF-16 の単位ごとに `\u` + 小文字 16 進 4 桁で出す（BMP の外の文字はサロゲート対）。
pub fn escape_string_with<E>(
    s: &str,
    mut sink: impl FnMut(&str) -> Result<(), E>,
) -> Result<(), E> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    sink("\"")?;
    let mut utf8 = [0u8; 4];
    for c in s.chars() {
        match c {
            '"' => sink("\\\"")?,
            '\\' => sink("\\\\")?,
            '\n' => sink("\\n")?,
            '\r' => sink("\\r")?,
            '\t' => sink("\\t")?,
            c if c.is_ascii() && !c.is_ascii_control() => sink(c.encode_utf8(&mut utf8))?,
            c => {
                let mut units = [0u16; 2];
                for &unit in c.encode_utf16(&mut units).iter() {
                    let mut buf = *b"\\u0000";
                    for (i, slot) in buf[2..].iter_mut().enumerate() {
                        *slot = HEX[usize::from((unit >> (12 - 4 * i)) & 0xf)];
                    }
                    // buf は ASCII だけなので UTF-8 として常に正しい。
                    sink(core::str::from_utf8(&buf).unwrap_or(""))?;
                }
            }
        }
    }
    sink("\"")
}

/// JSON の文字列リテラル（引用符つき）を `out` に足す。
///
/// 規則は [`escape_string_with`]。出力は ASCII だけになる。
pub fn push_string(out: &mut String, s: &str) {
    let _ = escape_string_with(s, |piece| {
        out.push_str(piece);
        Ok::<(), core::convert::Infallible>(())
    });
}

/// 整数または `null`（取得不能）を `out` に足す。
pub fn push_opt_u64(out: &mut String, v: Option<u64>) {
    match v {
        Some(n) => {
            let _ = write!(out, "{n}");
        }
        None => out.push_str("null"),
    }
}

/// 中央値を `out` に足す。整数か「整数 + .5」だけを正確な 10 進で書く。
///
/// 負・有限でない・上限（[`MAX_EXACT_NS`]）超え・端数が 0 でも 0.5 でもない値は書かず `false` を返す。
pub fn push_median(out: &mut String, v: f64) -> bool {
    if !v.is_finite() || v < 0.0 || v > MAX_EXACT_NS as f64 {
        return false;
    }
    let whole = v.trunc();
    let half = match v - whole {
        0.0 => false,
        0.5 => true,
        _ => return false,
    };
    let _ = write!(out, "{}", whole as u64);
    if half {
        out.push_str(".5");
    }
    true
}

/// 整数の配列（要素ごとに `null` があり得る）を `out` に足す。
pub fn push_opt_array(out: &mut String, values: impl IntoIterator<Item = Option<u64>>) {
    out.push('[');
    for (i, v) in values.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_opt_u64(out, v);
    }
    out.push(']');
}
/// 真偽または `null`（取得不能）を `out` に足す。
pub fn push_opt_bool(out: &mut String, v: Option<bool>) {
    out.push_str(match v {
        Some(true) => "true",
        Some(false) => "false",
        None => "null",
    });
}

/// 文字列の配列を `out` に足す。各要素は [`push_string`] を通る。
pub fn push_str_array<'a>(out: &mut String, values: impl IntoIterator<Item = &'a str>) {
    out.push('[');
    for (i, v) in values.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_string(out, v);
    }
    out.push(']');
}

/// 名前 → 文字列の表を `out` に足す。呼び手が渡す順（`BTreeMap` のキー順）のまま書く。
pub fn push_str_map<'a>(out: &mut String, entries: impl IntoIterator<Item = (&'a str, &'a str)>) {
    out.push('{');
    for (i, (k, v)) in entries.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_string(out, k);
        out.push(':');
        push_string(out, v);
    }
    out.push('}');
}

/// 名前 → 真偽の表を `out` に足す。呼び手が渡す順のまま書く。
pub fn push_bool_map<'a>(out: &mut String, entries: impl IntoIterator<Item = (&'a str, bool)>) {
    out.push('{');
    for (i, (k, v)) in entries.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_string(out, k);
        out.push(':');
        push_opt_bool(out, Some(v));
    }
    out.push('}');
}

/// 千分の一単位の整数を、固定 3 桁の小数の 10 進（例: `1.500`）で `out` に足す。
///
/// 浮動小数点を経由しないので、指数表記・NaN・無限大は出ない。
pub fn push_milli(out: &mut String, milli: u64) {
    let _ = write!(out, "{}.{:03}", milli / 1000, milli % 1000);
}

/// 1/4 刻みの非負の値（4 倍した整数）を、正確な 10 進（`N`・`N.25`・`N.5`・`N.75`）で `out` に足す。
///
/// 浮動小数点を経由しないので、指数表記・NaN・無限大は出ない。
pub fn push_quarter(out: &mut String, quarter_units: u64) {
    let _ = write!(out, "{}", quarter_units / 4);
    match quarter_units % 4 {
        1 => out.push_str(".25"),
        2 => out.push_str(".5"),
        3 => out.push_str(".75"),
        _ => {}
    }
}
