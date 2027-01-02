# 問合せの組の型・操作の口・確かめた解決先の台帳の所在（TASK-609）

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/query_set.rs` |
| 公開のパス | `fandhe_silicon_core::query_set::{QueryType, QuerySetDescriptor, QuerySetHandle, QuerySetOps, ResolveLedger, ResolveDestinationState, RecordedUse}` |
| device の口 | `Device::query_sets()`（`crates/core/src/device.rs`。既定は `None`） |
| 試験用の device | `crates/core/src/stub_device.rs`（feature `test-support`） |
| feature の条件 | 型・trait・台帳・`Device::query_sets()` は条件なし |

## 型の動き

- `QueryType` は `Timestamp`・`Occlusion`・`PipelineStatistics(PipelineStatisticsFlags)` の 3 種で `#[non_exhaustive]`。パイプライン統計は記録するフラグの組を値に持つ（大きさと指定の照らしは [query-check](query-check.md)）。外の crate の `match` には `_` の腕が要る。
- `QuerySetDescriptor` は `label`・`ty`・`count` を持つ `#[non_exhaustive]` の構造体。外の crate からは `QuerySetDescriptor::new(ty, count)` で作り、欄を書き換える。値は検査しない。
- `QuerySetHandle` は世代・識別子・device の識別子・種類・個数を持つ不透明な handle で、`Clone`・`Copy` を持たない。`ty()`・`count()` は作ったときの値を返す。
- `QuerySetOps` は `create_query_set`・`write_timestamp`・`resolve_query_set`・`destroy`（handle を消費・`Result` なし）・`timestamp_period` を持つ。`dyn QuerySetOps` で使える。

## 確かめた解決先の台帳

`ResolveLedger` は解決先のバッファの識別子ごとに `Unconfirmed { sequence }`（確かめていない）か `Confirmed`（確かめた）を持つ純粋な部品で、`unsafe` を使わない。

| 操作 | 動き |
| ---- | ---- |
| `register_resolve(buffer_id, sequence)` | 確かめていない状態にする（確かめた状態からも上書きする） |
| `observe_poll` / `observe_poll_ex` | `Complete` のときだけ、同じ通し番号の項目を確かめた状態にする |
| `observe_completion_result` | `Ok(())` のときだけ、同じ通し番号の項目を確かめた状態にする（待つ操作の結果を渡す） |
| `release(buffer_id)` | 項目を消す |
| `check_submission(&[RecordedUse])` | 記録の順に照らす。確かめていない解決先を使う記録と、同じ投入の中で解決より後にその解決先を使う記録を `InvalidArgument` で拒む。解決より前の使用と、同じ解決先への複数の解決は拒まない |
| `check_host_access(buffer_id)` | 確かめていない解決先を `InvalidArgument` で拒む。項目の無いバッファは通す |

照らしの関数は状態を変えない。拒否の文は固定の英語で、値を含まない。

## 試験用の device の動き

- `query_sets()` はどのプロファイルでも `Some`。
- 作成は個数を `validate_query_set_count` で照らし、`Timestamp` 以外は `Unsupported`。識別子は 1 から払い出し再利用せず、尽きたら `AllocationFailed`。`timestamp_period` は固定の `1.0`。
- `write_timestamp`・`resolve_query_set` は、記録先が開いていること・組の handle（別の device は `DeviceMismatch`、世代・破棄・種類・個数の違いは `InvalidArgument`）・添字と範囲・解決先の用途と整列を照らしてから記録先に記録を積む。拒むときは何も変えない。
- 投入（`submit`・`submit_many`）は積んだ記録を台帳に照らし、拒むときは何も投入しない。通ったときは投入の印の通し番号で解決先を登録する。
- `poll`・`poll_ex` の `Complete` と `wait_blocking` の `Ok` で確かめた状態になる。確かめるまで、解決先への `upload`・`download_*` は `InvalidArgument`。`free` で項目が消える。

## 試験

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/src/query_set.rs`（doctest・単体試験） | 型の動き・handle の往復・台帳の遷移 |
| `crates/core/tests/query_set_types.rs` | 記述子・種類・handle の値 |
| `crates/core/tests/query_set_ledger.rs` | 台帳の遷移と照らし・拒否の後に状態が変わらないこと |
| `crates/core/tests/query_set_device_default.rs` | `Device::query_sets()` の既定が `None` |
| `crates/core/tests/stub_device_query_sets.rs` | 試験用の device の作成・書き込み・解決・投入と台帳 |
| `crates/core/src/stub_device.rs`（単体試験） | 識別子が尽きた作成・`free` での項目の削除 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support,native-blocking-wait
make verify
```
