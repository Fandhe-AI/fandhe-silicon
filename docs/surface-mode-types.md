# 表示モードの型と一覧の作り方・解決（TASK-2320）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2320。

## 所在

- 実装: `crates/core/src/graphics/present_mode.rs`
- 公開のパス: `fandhe_silicon_core::graphics::{PresentMode, present_mode_list, resolve_present_mode}`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)、TASK-837）

| 関数 | 入力 | 返し |
| ---- | ---- | ---- |
| `present_mode_list` | 報告された値の列 `&[PresentMode]` | `Vec<PresentMode>` |
| `resolve_present_mode` | 要求の値と一覧 | `Result<PresentMode, ContractError>` |

## 表示モードの型と関数（1/6）

`PresentMode` は 6 値（`AutoVsync`・`AutoNoVsync`・`Fifo`・`FifoRelaxed`・`Immediate`・`Mailbox`）で、`#[non_exhaustive]`。既定値は `Fifo`。数値の判別子は公開しない。どちらの関数も状態を持たず、引数を変えない。

### 一覧の作り方

| 入力 | 返し |
| ---- | ---- |
| `AutoVsync`・`AutoNoVsync` | 無視する |
| 具体の値 | 重複を除き、最初に現れた順を保つ |
| 結果に `Fifo` がある | 末尾に `AutoVsync`・`AutoNoVsync` をこの順で足す |
| 結果に `Fifo` が無い | 足さない |

### 解決

| 入力 | 返し |
| ---- | ---- |
| 要求が一覧に無い（`Auto*` を含む） | `InvalidArgument` |
| 具体の値で一覧にある | その値 |
| `Auto*` で一覧に `Fifo` が無い | `InvalidArgument` |
| `AutoVsync` | 一覧に `FifoRelaxed` があればそれ、無ければ `Fifo` |
| `AutoNoVsync` | 一覧に `Immediate` があればそれ、無ければ `Mailbox`、無ければ `Fifo` |

拒否の文は英語で、操作の名前・指定した値・一覧を含む。

### 対応するテスト

- doctest: `present_mode_list`（重複の除去・`Auto*` の無視・末尾の足し）、`resolve_present_mode`（解決と拒否）
- `present_mode.rs` の `mod tests`: `auto_vsync_prefers_fifo_relaxed_then_fifo`・`auto_no_vsync_prefers_immediate_then_mailbox_then_fifo`・`concrete_value_returned_as_is`・`auto_rejected_when_list_has_no_fifo`・`auto_rejected_when_not_in_list`・`list_without_fifo_has_no_auto`・`list_ignores_reported_auto_and_appends_once`・`default_is_fifo`

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features graphics --lib graphics::present_mode
cargo test -p fandhe-silicon-core --features graphics --doc graphics::present_mode
```

## 段の表

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/6 | #19316 | 表示モードの型・既定値・一覧の作り方と解決 |
