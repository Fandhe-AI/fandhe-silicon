# Metal の背後実装の問合せの組の作成・破棄・周期（TASK-609）の所在と本リポの現状

Metal の背後実装は、`Device::query_sets()` から問合せの組の操作（`QuerySetOps`）を返す。その所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-609。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 純粋な部品 | `crates/contract/src/backend_metal.rs` の `QuerySetProbe`・`QuerySetSupport`・`capture_query_support`・`query_period`・`SampleBufferFailure`・`QuerySetTable`・`create_query_set_with`（`imp` の外） | 同ファイル |
| 下位への問い | `imp` の中の `MetalQueryProbe` | 同ファイル |
| 欄 | `imp` の中の `MetalDevice` の `query_support`・`timestamp_counter_set`・`query_sets` | 同ファイル |
| 標本の入れ物の作成 | `imp` の中の `MetalDevice::new_counter_sample_buffer` | 同ファイル |
| 操作 | `imp` の中の `impl QuerySetOps for MetalDevice` | 同ファイル |
| 試験の module | `backend_metal::query_set_tests`（`#[cfg(test)]`。device に触らない） | 下の「確かめ方」 |
| 範囲の守り | `crates/contract/tests/backend_metal_no_recording.rs` | 同ファイル |
| `unsafe` の個数 | `crates/contract/tests/backend_metal_unsafe_count.rs` の `EXPECTED` | 同ファイル |

## 動き

- `query_sets()` は、feature・プロファイルによらず `Some` を返す。
- 使えるかは、`MetalDevice::new` が 1 回だけ捕捉する。段の境界での標本の取得に対応し、名前が `timestamp` の counter set があるときに使える。能力の表と `MetalCapabilitySnapshot` は変えない。
- `create_query_set(desc)` は、次の順に照らしてから下位を呼ぶ:
    1. ロストの後は `DeviceLost`。
    2. 個数は `validate_query_set_count`。0 と 4096 超は `InvalidArgument`。
    3. 種類が `Timestamp` でなければ `Unsupported { op: "create_query_set", backend: Metal }`。
    4. 使えない device は同じ `Unsupported`。
- 標本の入れ物は、timestamp の counter set・個数・shared の storage・記述子の label で作る。作れなかったときは `BackendFailure { op: "create_query_set", backend: Metal, detail }` を返し、`detail` は固定の英語の文と失敗の種類の名前だけを持つ。表に項目は残らない。
- 識別子は 1 から払い出し、再利用しない。尽きたときは `AllocationFailed { requested_bytes }`（個数 × 8）を返し、作った入れ物は落とす。
- handle の世代は呼び出しの時点の device の世代で、種類と個数は作ったときの値をそのまま持つ。
- `destroy(query_set)` は、この device の識別子と世代が合う組だけを表から外す。別の device の handle・表に無い識別子・世代違いは何もしない。使った投入が終わっていない組は、手放しを遅らせ、回収の点（`release_finished`）で手放す。device の `Drop` は、表に残る組を欄の解放で落とす。
- `timestamp_period()` は、ロストの後は `DeviceLost`。使えない device と、周波数の口を持たない OS と、周波数が 0 の device は `Unsupported { op: "timestamp_period", backend: Metal }`（0 は返さない）。それ以外は 1e9 / 周波数（ナノ秒 / 刻み）を `f64` で返す。値は捕捉のときに 1 回だけ決め、時刻の対による校正はしない。周波数の口は `respondsToSelector` で有無を確かめてから呼ぶ。
- `write_timestamp`・`resolve_query_set` は `Unsupported { op, backend: Metal }` を返す。

## 作らない形

- `Occlusion`・`PipelineStatistics` の組。
- compute の標本の取得。
- 周波数の口が無い OS での既定の周期。

## 確かめ方

device の要らない試験（Linux でも流れる）:

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib query_set_tests
```

`10 passed` の形で通る。

macOS の型検査と守りの試験:

```bash
cargo clippy --target aarch64-apple-darwin -p fandhe-silicon-contract --all-targets --features backend-metal -- -D warnings
cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count --test backend_metal_no_recording
```
