//! 件数を引数で受けて集約（成功基準・報告の種類）を 1 行の JSON で標準出力に出すコマンド。
//!
//! 使い方は `detect-aggregate [--cell <route>:<class>:<d>,<m>,<u>]...
//! [--cell-disconnected <route>:<class>]... --fp <f>,<n>,<u>`。
//! `route` は `metal`・`vulkan`・`cuda`、`class` は `[A-Za-z0-9_-]` の 1〜32 字、件数は 10 進の非負整数。
//! `measure_detect::rate::judge_cell_counts`・`false_positive::judge_false_positive_counts`・
//! `aggregate::aggregate`・`report::render_json` を呼ぶ薄い入口で、出力は `render_json` の 1 行。
//!
//! 終了コード: 0 出力した（`--help` を含む） / 1 入力の違反（同じ経路とクラスの重複・件数のあふれ。
//! JSON は出さない） / 2 誤用（形式の誤り・`--fp` が 1 回でない・未知のオプション・位置引数）。
//! 形式の誤りは計算より先に判定するので、同じ引数に両方あれば 2 になる。
//! 標準エラーには固定の英語の文言と引数の番号だけを出し、入力の値は出さない。
//! ファイル・環境変数・時計・ネットワークは使わず、ファイルを作らない。
//! 手元でも CI でも同じ引数で流せる。

use std::process::ExitCode;

use measure_detect::DetectError;
use measure_detect::aggregate::{CellEntry, aggregate};
use measure_detect::false_positive::judge_false_positive_counts;
use measure_detect::rate::judge_cell_counts;
use measure_detect::report::render_json;
use measure_detect::route::Route;

const USAGE: &str = "usage: detect-aggregate [--cell <route>:<class>:<d>,<m>,<u>]... [--cell-disconnected <route>:<class>]... --fp <f>,<n>,<u>";

/// ASCII の数字だけの引数を `u64` として読む。空・`+`・小数・`u64` 超えは `None`。
fn parse_count(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u64>().ok()
}

/// `a,b,c` を 3 つの件数として読む。
fn parse_triple(s: &str) -> Option<[u64; 3]> {
    let mut it = s.split(',');
    let a = parse_count(it.next()?)?;
    let b = parse_count(it.next()?)?;
    let c = parse_count(it.next()?)?;
    if it.next().is_some() {
        return None;
    }
    Some([a, b, c])
}

fn parse_route(s: &str) -> Option<Route> {
    match s {
        "metal" => Some(Route::Metal),
        "vulkan" => Some(Route::Vulkan),
        "cuda" => Some(Route::Cuda),
        _ => None,
    }
}

fn valid_class(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// 読み終えた引数。セルは (経路, クラス, 件数, 接続)。
struct Parsed {
    cells: Vec<(Route, String, [u64; 3], bool)>,
    fp: [u64; 3],
}

fn misuse(index: usize, what: &str) -> (u8, String) {
    (2, format!("error: arg {index}: {what}\n{USAGE}"))
}

/// 引数をすべて読む。`Err` は (終了コード, 標準エラーの文言)。
fn parse(args: &[String]) -> Result<Parsed, (u8, String)> {
    let mut cells = Vec::new();
    let mut fp: Option<[u64; 3]> = None;
    let mut i = 0;
    while i < args.len() {
        let opt = args[i].as_str();
        if !opt.starts_with('-') {
            return Err(misuse(i + 1, "unexpected positional argument"));
        }
        if !matches!(opt, "--cell" | "--cell-disconnected" | "--fp") {
            return Err(misuse(i + 1, "unknown option"));
        }
        let Some(val) = args.get(i + 1) else {
            return Err(misuse(i + 1, "missing value"));
        };
        let vi = i + 2;
        match opt {
            "--cell" => {
                let parts: Vec<&str> = val.split(':').collect();
                let [r, c, n] = parts[..] else {
                    return Err(misuse(vi, "malformed --cell value"));
                };
                let (Some(route), true, Some(counts)) =
                    (parse_route(r), valid_class(c), parse_triple(n))
                else {
                    return Err(misuse(vi, "malformed --cell value"));
                };
                cells.push((route, c.to_string(), counts, true));
            }
            "--cell-disconnected" => {
                let parts: Vec<&str> = val.split(':').collect();
                let [r, c] = parts[..] else {
                    return Err(misuse(vi, "malformed --cell-disconnected value"));
                };
                let (Some(route), true) = (parse_route(r), valid_class(c)) else {
                    return Err(misuse(vi, "malformed --cell-disconnected value"));
                };
                cells.push((route, c.to_string(), [0, 0, 0], false));
            }
            _ => {
                if fp.is_some() {
                    return Err(misuse(i + 1, "--fp given more than once"));
                }
                let Some(t) = parse_triple(val) else {
                    return Err(misuse(vi, "malformed --fp value"));
                };
                fp = Some(t);
            }
        }
        i += 2;
    }
    let Some(fp) = fp else {
        return Err((2, format!("error: --fp is required\n{USAGE}")));
    };
    Ok(Parsed { cells, fp })
}

/// 引数から出力の文字列を作る。`Err` は (終了コード, 標準エラーの文言)。
fn run(args: &[String]) -> Result<String, (u8, String)> {
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        return Ok(USAGE.to_string());
    }
    let p = parse(args)?;
    let fail = |e: DetectError| (1u8, format!("error: {e}"));
    let mut entries = Vec::new();
    for (route, class, [d, m, u], connected) in p.cells {
        let result = judge_cell_counts(d, m, u, connected).map_err(fail)?;
        entries.push(CellEntry {
            route,
            class,
            result,
        });
    }
    let [f, n, u] = p.fp;
    let fp = judge_false_positive_counts(f, n, u).map_err(fail)?;
    let agg = aggregate(entries, fp).map_err(fail)?;
    Ok(render_json(&agg))
}

fn main() -> ExitCode {
    // `args()` は非 Unicode で panic し入力のバイト列を診断に出すため `args_os()` で取る。
    // 変換できない引数は固定の 1 文字に置き換え、ふつうの形式の誤りと同じ終了コード 2 に落とす。
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.into_string().unwrap_or_else(|_| "\u{FFFD}".to_string()))
        .collect();
    match run(&args) {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err((code, msg)) => {
            eprintln!("{msg}");
            ExitCode::from(code)
        }
    }
}
