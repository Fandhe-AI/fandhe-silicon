//! 変異体の検出の結果を数える純粋関数の置き場（変異体ごとの分類と、検出率の下限・上限・セルのラベル）。
//!
//! 測定専用の別 workspace `measure/` に置く crate で、製品の crate（`crates/`）からは使われない。
//! 変異体 1 件の入力から分類を出す `classify` を持つ。
//! 無害な変異体 1 件の入力から分類を出す `harmless::classify_harmless` も持つ。
//! 無害な変異体の分類の列から偽陽性率の下限・上限とラベルを出す `false_positive::judge_false_positive` も持つ。
//! セルの集計結果を経路ごとに合算して下限・上限とラベルを出す `route::judge_route` と、3 経路のラベルから全経路で未達に当たるかを出す `route::all_routes` も持つ。
//! セル・経路・偽陽性率の結果から成功基準と報告の種類を出す `aggregate::aggregate` と、それを 1 行の JSON にする `report::render_json` も持つ。
//! 件数から検出率の下限・上限を出す `rate::bounds`・ラベルを出す `rate::label`・セルのラベルを出す `rate::judge_cell` も持つ。
//! 件数を引数で受けて下限・上限とラベルを 1 行の JSON で出すコマンド `detect-bounds`（`src/bin/`）もある。
//! 件数を引数で受けて集約を 1 行の JSON で出すコマンド `detect-aggregate`（`src/bin/`）もある。
//! 経路と列の組ごとにセルの状態を持つ一覧表 `means_table::MeansTable` と、それを 1 行の JSON にする `MeansTable::render_json` も持つ。
//! 一覧表を測定ごとに追記する台帳 `means_table::Ledger` と、経路ごとに状態の種類で列を返す `MeansTable::columns_in`・`MeansTable::applied_columns`・`Ledger::applied_columns` も持つ。
//! 一覧表を期待と照らす `means_table::check_expectations` と、一覧表を引数で組み立てて照らし 1 行の JSON で出すコマンド `detect-means-table`（`src/bin/`）もある。
//! `cargo test` の標準出力から試験ごとの結果を読む `testout::parse_tests`・標準エラーから signal の番号を読む `testout::signal_reports` と、基準と変異体の run から判定を返す `d1::judge`（Unix のみ）も持つ。
//! 作業ツリーで `supervise` を通して `cargo` のビルドと試験を流す `d1::run_tree`・`d1::run_d1`（Unix のみ）と、型で拒否を作り直しの対象とする `d1::is_rebuild_target` も持つ。
//! 本 crate は device に触れない。`supervise`・`d1`（どちらも Unix のみ）を除く lib の module は、ファイルを読まず、時計を使わない（ファイルを読むのは `src/bin/` のコマンドで、`detect-manifest` は引数のパスの通常のファイルだけを読む）。
//! `supervise` は子プロセスを起動し、打ち切りの待ちに時計を使う。`d1` の `run_tree`・`run_d1` は作業ツリーを指定して子プロセスを起動する（`d1::judge` は純粋関数）。
//! 変異体の一覧の型と、JSON を読む `manifest::parse`・正規の形で書き出す `Manifest::render_json` も持つ。
//! 一覧の SHA-256 `freeze::manifest_digest` と、凍結の記録の書き出し・読み込み・照らし `freeze::freeze`・`freeze::verify` も持つ。
//! 2 つの一覧の差を種類別に返す `manifest_diff::diff` も持つ。
//! 一覧の件数を経路と分類の組ごとに期待と照らし、無害な要素の審査の記録と `observations` の ID を照らす `manifest_check::check` も持つ。
//! 一覧と凍結の記録のファイルを引数で受けて、検査・凍結の記録の書き出し・照らし・差の列挙をするコマンド `detect-manifest`（`src/bin/`）もある。
//! 審査の確認の記録の型と、JSON を読む `review_record::parse`・正規の形で書き出す `ReviewRecord::render_json` も持つ。
//! 一覧と審査の確認の記録を突き合わせて、4 種類・打ち切りの秒数・`bounds`・必須の注記の違反を返す `review_check::check` も持つ。
//! 一覧と審査の確認の記録のファイルを引数で受けて違反を出すコマンド `detect-review`（`src/bin/`）もある。
//! 順序の記録の型と、JSON を読む `order_record::parse`・正規の形で書き出す `OrderRecord::render_json` も持つ。
//! 順序の記録と一覧と凍結の記録を照らして違反を返す `order_check::check_order` も持つ。
//! 作業の場の記録・規則の型と、JSON を読む `view_check::parse_record`・`view_check::parse_rules`、混入の違反を返す `view_check::check_view` も持つ。
//! 順序の記録と一覧と凍結の記録のファイル、作業の場の記録と規則のファイルを引数で受けて違反を出すコマンド `detect-order`（`src/bin/`）もある。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1082・TASK-1083・TASK-1090（ポインタのみ）。

pub mod aggregate;
pub mod classify;
#[cfg(unix)]
pub mod d1;
pub mod false_positive;
pub mod freeze;
pub mod harmless;
pub mod manifest;
pub mod manifest_check;
pub mod manifest_diff;
pub mod means_table;
pub mod order_check;
pub mod order_record;
pub mod rate;
pub mod report;
pub mod review_check;
pub mod review_record;
pub mod route;
#[cfg(unix)]
pub mod supervise;
pub mod testout;
pub mod view_check;

use std::fmt;

/// 本 crate の失敗。不整合な入力を分類に倒さず、必ずこの型で返す。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DetectError {
    /// 数える組が空。
    EmptyCounted,
    /// 数える組に重複がある。
    DuplicateCounted,
    /// 数える組のうち結果が無い組がある。
    MissingResult,
    /// 数える組に無い組の結果がある。
    UnexpectedResult,
    /// 同じ組の結果が重複している。
    DuplicateResult,
    /// 同じ経路とクラスのセルが 2 つ以上ある。
    DuplicateCell,
    /// 分母が 0。
    ZeroDenominator,
    /// 件数または積の計算があふれた。
    Overflow,
}

impl fmt::Display for DetectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            Self::EmptyCounted => "counted pairs are empty",
            Self::DuplicateCounted => "counted pairs contain a duplicate",
            Self::MissingResult => "a counted pair has no result",
            Self::UnexpectedResult => "a result is not in the counted pairs",
            Self::DuplicateResult => "a pair has more than one result",
            Self::DuplicateCell => "a cell for the same route and class appears more than once",
            Self::ZeroDenominator => "denominator is zero",
            Self::Overflow => "arithmetic overflow",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for DetectError {}
