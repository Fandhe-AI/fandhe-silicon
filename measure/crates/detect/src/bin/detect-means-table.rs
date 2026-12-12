//! 一覧表を引数で組み立て、期待と照らして 1 行の JSON で標準出力に出すコマンド。
//!
//! 使い方は `detect-means-table --id <id> [--cell <route>:<column>:<state>]...
//! [--expect <route>:<column>:<kind>]...`。
//! `--cell` の値は `not-applicable`・`not-applied`・`applied:<n>`・`not-run:<reason>:<n>`、
//! `--expect` の値は `applied`・`not-applicable`・`not-run`・`not-applied`・`not-run:<reason>`。
//! `measure_detect::means_table` の `MeansTable`・`Expectation`・`check_expectations` を呼ぶ薄い入口で、
//! 出力は `MeansTable::render_json` の 1 行。
//!
//! 終了コード: 0 出力した（`--help` を含む） / 1 入力の違反（同じ組の重複・件数 0・期待との食い違い。
//! JSON は出さない） / 2 誤用（形式の誤り・`--id` が 1 回でない・未知のオプション・位置引数）。
//! 形式の誤りは入力の違反より先に判定するので、同じ引数に両方あれば 2 になる。
//! 標準エラーには固定の英語の文言と引数の番号、食い違った組の経路と列の名前だけを出し、入力の値は出さない。
//! ファイル・環境変数・時計・ネットワークは使わず、ファイルを作らない。
//! 手元でも CI でも同じ引数で流せる。

use std::process::ExitCode;

use measure_detect::means_table::{
    CellState, Column, Expectation, MeansTable, StateKind, TableError, TableRoute,
    check_expectations,
};

const USAGE: &str = "usage: detect-means-table --id <id> [--cell <route>:<column>:<state>]... [--expect <route>:<column>:<kind>]...";

/// ASCII の数字だけの引数を `u64` として読む。空・`+`・小数・`u64` 超えは `None`。
fn parse_count(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u64>().ok()
}

fn parse_route(s: &str) -> Option<TableRoute> {
    TableRoute::ALL.into_iter().find(|r| r.as_str() == s)
}

fn parse_column(s: &str) -> Option<Column> {
    Column::ALL.into_iter().find(|c| c.as_str() == s)
}

/// 読み終えた引数。
struct Parsed {
    id: String,
    cells: Vec<(TableRoute, Column, CellState)>,
    expects: Vec<Expectation>,
}

fn misuse(index: usize, what: &str) -> (u8, String) {
    (2, format!("error: arg {index}: {what}\n{USAGE}"))
}

/// 理由の形を公開の `Expectation::new` で確かめる。
fn reason_ok(route: TableRoute, column: Column, reason: &str) -> bool {
    Expectation::new(route, column, StateKind::NotRun, Some(reason)).is_ok()
}

fn parse_cell(val: &str) -> Option<(TableRoute, Column, CellState)> {
    let parts: Vec<&str> = val.split(':').collect();
    let route = parse_route(parts.first()?)?;
    let column = parse_column(parts.get(1)?)?;
    let state = match parts[2..] {
        ["not-applicable"] => CellState::NotApplicable,
        ["not-applied"] => CellState::NotApplied,
        ["applied", n] => CellState::Applied {
            mutants: parse_count(n)?,
        },
        ["not-run", reason, n] => {
            if !reason_ok(route, column, reason) {
                return None;
            }
            CellState::NotRun {
                reason: reason.to_string(),
                mutants: parse_count(n)?,
            }
        }
        _ => return None,
    };
    Some((route, column, state))
}

fn parse_expect(val: &str) -> Option<Expectation> {
    let parts: Vec<&str> = val.split(':').collect();
    let route = parse_route(parts.first()?)?;
    let column = parse_column(parts.get(1)?)?;
    let (kind, reason) = match parts[2..] {
        ["applied"] => (StateKind::Applied, None),
        ["not-applicable"] => (StateKind::NotApplicable, None),
        ["not-run"] => (StateKind::NotRun, None),
        ["not-applied"] => (StateKind::NotApplied, None),
        ["not-run", r] => (StateKind::NotRun, Some(r)),
        _ => return None,
    };
    Expectation::new(route, column, kind, reason).ok()
}

/// 引数をすべて読む。`Err` は (終了コード, 標準エラーの文言)。
fn parse(args: &[String]) -> Result<Parsed, (u8, String)> {
    let mut id: Option<String> = None;
    let mut cells = Vec::new();
    let mut expects = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let opt = args[i].as_str();
        if !opt.starts_with('-') {
            return Err(misuse(i + 1, "unexpected positional argument"));
        }
        if !matches!(opt, "--id" | "--cell" | "--expect") {
            return Err(misuse(i + 1, "unknown option"));
        }
        let Some(val) = args.get(i + 1) else {
            return Err(misuse(i + 1, "missing value"));
        };
        let vi = i + 2;
        match opt {
            "--id" => {
                if id.is_some() {
                    return Err(misuse(i + 1, "--id given more than once"));
                }
                if MeansTable::new(val).is_err() {
                    return Err(misuse(vi, "malformed --id value"));
                }
                id = Some(val.clone());
            }
            "--cell" => match parse_cell(val) {
                Some(c) => cells.push(c),
                None => return Err(misuse(vi, "malformed --cell value")),
            },
            _ => match parse_expect(val) {
                Some(e) => expects.push(e),
                None => return Err(misuse(vi, "malformed --expect value")),
            },
        }
        i += 2;
    }
    let Some(id) = id else {
        return Err((2, format!("error: --id is required\n{USAGE}")));
    };
    Ok(Parsed { id, cells, expects })
}

fn violation(e: &TableError) -> (u8, String) {
    (1, format!("error: {e}"))
}

/// 引数から出力の文字列を作る。`Err` は (終了コード, 標準エラーの文言)。
fn run(args: &[String]) -> Result<String, (u8, String)> {
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        return Ok(USAGE.to_string());
    }
    let p = parse(args)?;
    for (i, (r, c, _)) in p.cells.iter().enumerate() {
        if p.cells[..i].iter().any(|(pr, pc, _)| pr == r && pc == c) {
            return Err((1, "error: duplicate --cell pair".to_string()));
        }
    }
    let mut table = MeansTable::new(&p.id).map_err(|e| violation(&e))?;
    for (r, c, s) in p.cells {
        table.set(r, c, s).map_err(|e| violation(&e))?;
    }
    if !p.expects.is_empty() {
        let mismatches = check_expectations(&table, &p.expects).map_err(|e| violation(&e))?;
        if !mismatches.is_empty() {
            let lines: Vec<String> = mismatches
                .iter()
                .map(|m| format!("mismatch: {}:{}", m.route.as_str(), m.column.as_str()))
                .collect();
            return Err((1, lines.join("\n")));
        }
    }
    Ok(table.render_json())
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
