# 診断メッセージの型（TASK-1562）の所在と本リポの現状

TASK-1562 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1562。ポインタのみ）。内容・理由・経緯は本書に置かない。

## メッセージの型と重大度と種類の写し（2/6）


### 所在

- ファイル: `crates/core/src/diagnostic_message.rs`
- 公開のパス: `fandhe_silicon_core::diagnostic_message`（feature の条件なし）
- `MessageSeverity`: `Info`・`Warning`・`Error`・`Fatal` の 4 値（`non_exhaustive`。この順で `Ord`）
- `LogKind`: `Verbose`・`Info`・`Warning`・`Error` の 4 値（`non_exhaustive`）
- `MessageSource`: `Foundation`・`Backend(BackendKind)`（`non_exhaustive`）
- `DiagnosticMessage`: 欄は非公開。構築は `from_log` と `from_foundation` の 2 つ
- 上限: `MESSAGE_BODY_LIMIT = 4096`（本文の UTF-8 のバイト数）

### 振る舞い

| 操作 | 入力・状態 | 動き |
| ---- | ---------- | ---- |
| `LogKind::severity` | `Verbose`・`Info` | `Info` |
| `LogKind::severity` | `Warning`・`Error` | 同じ名の重大度 |
| `from_log` | 常に | 重大度は種類から決まり、種類は `Some`、出どころは `Backend`。`Fatal` にならない |
| `from_foundation` | 4 つの重大度 | 引数の重大度のまま、種類は `None`、出どころは `Foundation`。`Fatal` でも panic しない |
| 本文 | 上限以下 | そのまま。`is_body_truncated` は偽 |
| 本文 | 上限を超える | 上限以下で最も長い UTF-8 の文字の境界で切る。`is_body_truncated` は真。印は足さない |

- 改行・言語は変えない
- 標準出力・標準エラーへは出さない

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib diagnostic_message
cargo test -p fandhe-silicon-core --doc diagnostic_message
```
