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

## 診断の口と既定の保持と配送の部品（3/6）

### 所在

- ファイル・公開のパスは 2/6 と同じ（`crates/core/src/diagnostic_message.rs`）
- `DiagnosticMessageCallback`: 登録する関数の型。native は `Send`、wasm32 は `Send` を求めない
- `DiagnosticMessageNotify`: 登録 `set_diagnostic_message_callback` と取り出し `take_diagnostic_messages` の trait（`dyn` で使える。既定の method は無い）
- `RetainedMessages`: 取り出しの戻り（`non_exhaustive`）。`messages`・`into_messages`・`overflow_count(severity)`
- `DiagnosticMessageRouter`: 1 つの lock に登録・保持・待ち列を持つ部品。`deliver`・`enqueue`・`deliver_pending`
- 上限: `MESSAGE_RETENTION_LIMIT = 64`（保持した列と次に配る列の合計）

### 振る舞い

| 操作 | 関数がある・実行中でない | 関数の実行中 | 関数が無い |
| ---- | ---------------------- | ------------ | ---------- |
| `deliver` | 次に配る列を古い順に、続けて今回の値を、lock の外で渡す | 次に配る列に積む | 次に配る列を持っておく列へ移し、続けて積む |
| `enqueue` | 次に配る列に積むだけで関数は呼ばない | 同左 | 同左 |
| `deliver_pending` | 次に配る列を古い順に渡す | 何もしない | 次に配る列を持っておく列へ移す |
| 登録 | 置き換える。実行中の呼びは旧関数で自分の列を渡し終える | 同左 | 次に配る列を持っておく列へ移してから登録する |
| 取り出し | 持っておく列と件数を返して空にする。次に配る列は含めない | 同左 | 次に配る列を移してから同じ |

- 上限を超えた分は捨て、重大度ごとの件数で数える。重大度で押し出さない
- 登録の前に持った分は、登録の時点で関数へ渡さない
- 実行中に積まれた分は、その配送では拾わず次の呼び出しで配る
- 関数が panic しても登録と未配達の列を戻す。戻しきれない分は重大度ごとに数える
- 旧関数の破棄は lock を手放してから行う。lock が毒化していても panic しない
- 本文は足さず・変えず、標準出力・標準エラーへ出さない

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib diagnostic_message
cargo test -p fandhe-silicon-core --doc diagnostic_message
```

## 背後実装の側の破棄の件数の報告（4/6）

### 所在

- ファイル・公開のパスは 2/6 と同じ（`crates/core/src/diagnostic_message.rs`）
- `DroppedLogCount`: 件数の戻りの型（`non_exhaustive`）。`Counted(u64)` と `Unavailable`。`Unavailable` は `Counted(0)` とは別の値
- `DroppedLogReport`: device ごとの累計を返す `dropped_log_count` の trait（`dyn` で使える。既定の method は無い）
- `DroppedLogCounter`: 件数を持つ部品。`counting`（0 件から数える）・`unavailable`（件数を得られない）・`record`・`report_increase`

### 振る舞い

| 操作 | 数える部品 | 件数を得られない部品 |
| ---- | ---------- | -------------------- |
| `record(n)` | 累計と未通知の分に飽和加算で足す。関数は呼ばない | 何もしない |
| `report_increase(router)` | 未通知の分が 0 より大きければ `Warning` を 1 件 `deliver` し、未通知を 0 に戻す | 何も届けない |
| `dropped_log_count` | `Counted(累計)`。読んでも減らない | `Unavailable` |

- 通知は種類なし・出どころは基盤自身。本文は決まった英語の句に増えた件数の数字だけを続ける
- 増えた回ごとに 1 件。続けて呼んでも 2 件目は出ない
- 届けた後の扱い（保持・上限・溢れの件数）は 3/6 の `deliver` に従う
- 累計が `u64::MAX` に達しても巻き戻らず、その後の増えた分は次の通知に出る
- 部品の lock は毒化していても panic せず、配送は自分の lock を手放してから行う
- 標準出力・標準エラーへ出さない

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib diagnostic_message
cargo test -p fandhe-silicon-core --doc diagnostic_message
```
