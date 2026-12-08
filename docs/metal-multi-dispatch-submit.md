# Metal で同じカーネルを N 回記録して 1 回で投入する試験（TASK-637）の所在と本リポの現状

同じ記録先に同じカーネルの `dispatch_ex` を N 回記録して 1 回で `submit` する流しの本体と、CPU の参照・判定・期待する記録の列の所在を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-637。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 流しの本体 | `crates/contract/src/dispatch_flow.rs` の `run_repeated`（単体試験のビルドの中だけ） | `git grep -n "fn run_repeated" -- crates/contract/src/dispatch_flow.rs` |
| 純粋な部品と単体試験 | `crates/contract/src/metal_multi_dispatch_device_tests.rs` | `git grep -n "fn " -- crates/contract/src/metal_multi_dispatch_device_tests.rs` |
| mod の条件 | `lib.rs` の `#[cfg(all(test, feature = "backend-metal", feature = "test-support"))]` | `git grep -n -B1 "mod metal_multi_dispatch_device_tests" -- crates/contract/src/lib.rs` |
| 共通の控えと照らし | [metal-dispatch-bindings](metal-dispatch-bindings.md) | 同左 |

## 流しの本体と CPU の参照（1/4）

### `run_repeated`

`run_repeated(device, kernel, initial, count)` は次の順で流す。失敗は固定の語の `RunError` で、確保したバッファは成否に関わらず解放する。

| 順 | 手順 | 失敗の語（step） |
| -- | ---- | ---------------- |
| 1 | `count` が 0 なら確保の前に断る（段 `repeat`） | `check` / `zero-count` |
| 2 | `compute()` を取る | `compute` / `no-compute` |
| 3 | `create_pipeline` を 1 回だけ呼ぶ | `pipeline` |
| 4 | バッファを 1 つ確保して `initial` を書き込む | `allocate`・`upload` |
| 5 | `dispatch_ex` を `count` 回記録する。束縛は slot 0 の 1 つ（`offset` 0）、定数・起動の形は毎回同じ | `dispatch` |
| 6 | `submit` を 1 回呼び、`wait_blocking` で待ち、`poll` が `Complete` を返すことを確かめる | `submit`・`wait`・`poll` / `not-complete` |
| 7 | バッファ全体を読み、長さを照らして返す | `download` / `length-mismatch` |

### カーネル・入力・参照・判定

- カーネル: `kernel` が 1 つの MSL。束縛 slot 0 は `device float*`、定数 slot 1 は要素数の `uint`。添字が要素数以上なら何もせず、それ以外は `x[i] += 1.0f`
- 入力: 要素数 64、`x[i] = i`。起動は threadgroup 1 つ・スレッド 64
- 参照: `count` 回の後の `x[i] = i + count`。`count` が 0 は `EmptyScale`、`2^24 - 64` を超える値は `SizeOverflow`
- 判定: `stage_verdict`（`compare_f32`・`T1`）で比べ、参照が作れなければ `Mismatch`
- 期待する記録の列: `count` 件の `ExpectedDispatch`（束縛 1・定数は slot 1 に要素数）。確保は 1 件で、使い回す数は `count - 1`

### 単体試験

| 試験 | 断言 |
| ---- | ---- |
| `dispatch_flow::pure_tests::the_same_kernel_is_recorded_n_times_in_one_submit` | N = 1・8 で出力が各要素 + N、`CallProbe::finish` が `Match`、解放していないバッファ 0・dispatch N・投入 1。2 回目のパイプラインの作成を失敗させても成功する |
| `dispatch_flow::pure_tests::the_repeated_run_rejects_zero_and_frees_on_every_failure` | 0 回は確保の前に断る。手順ごとの失敗で上の語が返り、解放していないバッファは 0 |
| `metal_multi_dispatch_device_tests::pure_tests` | 参照・回数の検査・判定・期待する記録の列・使い回す数・起動の形・MSL の入口が 1 つ |

## 確かめ方

Linux でも流れる、device に触れない試験。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,test-support \
  --lib -- dispatch_flow metal_multi_dispatch_device_tests::pure_tests
```

macOS 向けの型検査。

```bash
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin \
  --features backend-metal,native-blocking-wait,test-support --lib --tests -- -D warnings
```
