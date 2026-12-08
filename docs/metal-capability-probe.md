# Metal の背後実装の能力の問合せの probe（TASK-182）の所在と本リポの現状

Metal の背後実装の能力の問合せのうち、3 機能の probe の登録の表・`S3` を返す純粋な規則・device の作成時の probe と接続の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。能力の表と問合せは [metal-capability-query](metal-capability-query.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-182。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 登録の表 | `crates/contract/src/backend_metal.rs` の `METAL_PROBE_TABLE`（行の型 `MetalProbeRow`・行数 `METAL_PROBE_COUNT`・ソースの定数 `METAL_PROBE_SOURCE_*`） | `grep -n -e 'METAL_PROBE_TABLE' -e 'struct MetalProbeRow' crates/contract/src/backend_metal.rs` |
| 結果の型 | `MetalProbeSnapshot`（登録の表の行の順に「通ったか」を持つ。`passed(feature)` は登録の無い鍵で `false`） | `grep -n 'struct MetalProbeSnapshot' crates/contract/src/backend_metal.rs` |
| 規則の関数 | `metal_probe_apply`・`metal_capability_with_probe`・定数 `METAL_PROBE_PASSED_QUERY`。下位の API を呼ばない純粋な関数 | `grep -n -e 'fn metal_probe_apply' -e 'fn metal_capability_with_probe' crates/contract/src/backend_metal.rs` |
| device の欄と probe の流し方 | `MetalDevice` の欄 `probe`（試験専用の `probe_compile_calls`）・`MetalDevice::run_probes`・`compile_probe_row`。`MetalDevice::new` が 1 回だけ流す | `grep -n -e 'fn run_probes' -e 'fn compile_probe_row' crates/contract/src/backend_metal.rs` |
| 純粋な部品 | `metal_probe_run`（行の順に閉包を 1 回ずつ呼ぶ）・`metal_probe_inject`（差し込みを結果に当てる） | `grep -n -e 'fn metal_probe_run' -e 'fn metal_probe_inject' crates/contract/src/backend_metal.rs` |
| 差し込みの欄 | `Faults::probe_compile_fails`・`Faults::probe_compile_fails_for`。`request_with` が `MetalDevice::new` の後に当てる | `grep -n 'probe_compile_fails' crates/contract/src/backend_metal.rs` |
| 試験 | `backend_metal::capability_tests`（置き換えた 1 本）・`backend_metal::probe_rule_tests`・`backend_metal::probe_fault_tests`。device に触らない | `cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::` |

絞った形は `cargo test -p fandhe-silicon-contract --all-features --lib -- backend_metal::capability_tests backend_metal::probe_rule_tests backend_metal::probe_fault_tests`。

## 登録の表と S3 を返す規則（1/4）

### 登録の表

| 鍵 | 入口名 | 使う構文 |
| -- | ------ | -------- |
| `FEATURE_SHADER_F16` | `fandhe_probe_f16` | `half`・`fma` |
| `FEATURE_SUBGROUP` | `fandhe_probe_subgroup` | `simd_sum` |
| `FEATURE_SHADER_FLOAT32_ATOMIC` | `fandhe_probe_float32_atomic` | `atomic<float>`・`atomic_store_explicit`・`atomic_fetch_add_explicit` |

ソースは `backend_metal.rs` の中の定数で、`#include <metal_stdlib>` と `using namespace metal;` で始まる。バージョンの条件（`#if`）は付けない。

### 規則

`metal_capability_with_probe(snapshot, probe, feature)` は `metal_capability_of(snapshot, feature)` の値 `base` に `metal_probe_apply` を当てる。

| `base.level` | `probe` | `feature` | 戻り |
| ------------ | ------- | --------- | ---- |
| `S2` | `Some` で、その機能が通った | 登録の鍵 | `S3`・理由なし・根拠 `ProbeCompile`（`METAL_PROBE_PASSED_QUERY`） |
| `S2` | `None`、またはその機能が通らない | どれでも | `base` のまま |
| `S2` | `Some` で全行が通った | 登録の無い鍵 | `base` のまま |
| `S0`・`Unsupported`（`Unlisted` を含む） | どれでも | どれでも | `base` のまま |

`metal_capability_of` の署名と値は変えていない。

### 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `capability_tests::s3_is_returned_only_for_probed_keys_when_s2_holds` | probe が無い・全行が通らないときは全鍵で `S0`・`S2`・`Unsupported` のどれか。全行が通ったときは `base` が `S2` の登録の鍵だけが `METAL_PROBE_PASSED_QUERY`、ほかは `base` と同じ。世代 9 の捕捉で `S3` になる鍵の集合が登録の 3 鍵と一致する |
| `probe_rule_tests::table_has_three_distinct_registered_keys_with_family_rows` | 3 行・鍵と入口名が重ならない・鍵が `FEATURE_QUERY_KEYS` にある・`METAL_FEATURE_TABLE` に `MetalRule::AppleFamily` の行がある |
| `probe_rule_tests::sources_contain_their_entry_and_syntax` | 各ソースが入口の宣言と使う構文を含む |
| `probe_rule_tests::rule_matches_the_expected_table_for_every_capture_and_probe` | 捕捉 5 つ（失敗・family なし・世代 1・6・9）× probe 3 通り（`None`・全行が通らない・全行が通った）× 登録の 3 鍵を、リテラルの期待の表と照らす |
| `probe_rule_tests::one_failed_row_leaves_only_that_key_at_s2` | 1 行だけ通らないとき、その鍵だけが `S2`・`RuntimeApi` のまま |
| `probe_rule_tests::unregistered_keys_follow_the_table_even_when_all_probes_passed` | 登録の無い鍵は全行が通った probe でも `metal_capability_of` の戻りのまま |
| `probe_rule_tests::apply_keeps_every_base_other_than_s2` | `S2` 以外の `base` は変わらず、`S2` は通った行だけ `S3` になる |
| `probe_rule_tests::returned_values_pass_the_common_checks`（feature `test-support`） | 全鍵 × 捕捉 5 つ × probe 3 通りの戻りが `check_query` を通る |

### 置き換えた試験の assert（前 → 後）

| 前 | 後 |
| -- | -- |
| `no_key_returns_s3_or_above`: 全鍵・全捕捉で `metal_capability_of` の段階が `S0`・`S2`・`Unsupported` のどれか | `s3_is_returned_only_for_probed_keys_when_s2_holds`: probe が `None`・全行が通らないときの `metal_capability_with_probe` について同じ assert。加えて、全行が通ったときに登録の 3 鍵だけが `S3`・`ProbeCompile`、ほかは `metal_capability_of` の戻りと同じ |

### 確かめの出力

```text
running 15 tests
...
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 1363 filtered out
```

## request の中の probe と接続（2/4）

### probe の流し方

`MetalDevice::new` が `capture_capabilities` の後に、登録の表の行の順に 1 回ずつコンパイルして結果を `probe` に保つ。流すのは device を作るときの 1 回だけで、`query`・`query_ex` は保った結果を読むだけで下位の API を呼ばない。

1 行のコンパイルは `compile_probe_row` が行い、次の順に進む。どこかで失敗した行は「通らなかった」になる。

1. `newLibraryWithSource_options_error`（コンパイルの設定は渡さない）
2. `newFunctionWithName`（行の入口名）
3. `newComputePipelineStateWithFunction_error`

作った library・function・pipeline は捨てる。パイプラインの表には登録せず、ハンドルも作らない。実行・投入・device のメモリへの書き込みはしない。

### query・query_ex

device の `query`・`query_ex` は `metal_capability_with_ledger(capabilities, probe, feature)` を返す（`query` はその段階）。probe の規則の値（`metal_capability_with_probe`）に台帳の規則を重ねた値で、`S4` の条件は [metal-capability-ledger](metal-capability-ledger.md) に置く。`metal_capability_with_probe` は表の戻りが `S2` で、その機能の行が通ったときだけ `S3`・理由なし・`ProbeCompile` を返す。`S0`・`Unsupported`・`Unlisted` は変わらない。

### 差し込み

`request_with` は `MetalDevice::new` の後に、`apple_family_no_above`・`capability_capture_fails` と同じ場所で `metal_probe_inject` を当てる。

| `Faults` の欄 | 効果 |
| ------------- | ---- |
| `probe_compile_fails` | 全行を通らなかったことにする |
| `probe_compile_fails_for` | その鍵の行だけを通らなかったことにする（登録の無い鍵は何も変えない） |

### 試験（device に触らない）

| 試験 | 確かめること |
| ---- | ------------ |
| `probe_fault_tests::run_calls_the_closure_once_per_row_in_table_order` | 閉包が表の行の順に 1 回ずつ呼ばれ、戻りが結果にそのまま入る |
| `probe_fault_tests::inject_gives_the_expected_value_for_every_combination` | 入力の結果 4 通り × `fails_all` 2 通り × 鍵 5 通り（なし・登録の 3 鍵・登録の無い鍵）の戻りがリテラルの期待と一致する |
| `probe_fault_tests::s3_requires_a_table_s2_and_a_row_that_was_not_failed` | 捕捉 5 つ × 差し込み 5 通り × 登録の 3 鍵で、`S3` になるのは表の戻りが `S2` で行が落とされていない組だけ。ほかは `metal_capability_of` と同じ |
| `probe_fault_tests::injecting_an_unregistered_key_changes_no_key` | 登録の無い鍵の差し込みは結果を変えない |

### device の値の期待の直し（前 → 後）

| 場所 | 前 | 後 |
| ---- | -- | -- |
| `backend_metal_capability.rs` の `EXPECTED` の `FEATURE_SHADER_F16` | `S2` | `S4_LEDGER`（`S4`・理由なし・`ImplementationLedger`） |
| 同 `FEATURE_SUBGROUP` | `S2` | `S4_LEDGER` |
| 同 `FEATURE_SHADER_FLOAT32_ATOMIC` | `S2` | `S4_LEDGER` |
| `family_no_device_tests::a_no_above_the_ceiling_gives_the_table_values_over_the_device` の期待 | 表の値 `values[c]` | 表の値に全行が通った probe の規則と台帳の規則を当てた値 |
| [metal-capability-query](metal-capability-query.md) の device の値の文 | 表だけから答える・`S3` 以上の分岐は無い | 表と保った probe の結果と台帳から答える |
| [metal-family-answer](metal-family-answer.md) の device の試験の行 | 1/3 の表の値 | 表の値に probe の規則と台帳の規則を当てた値 |

### 確かめの出力

```text
$ cargo test -p fandhe-silicon-contract --all-features --lib -- backend_metal::capability_tests backend_metal::probe_rule_tests backend_metal::probe_fault_tests
running 19 tests
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 1389 filtered out
```

## device の試験（3/4）

### 置き場

- `crates/contract/tests/backend_metal_capability.rs`（`required-features` は `backend-metal` と `test-support`）
- `crates/contract/src/backend_metal.rs` の `imp` の `probe_device_tests`（feature の条件なし）

どの試験も `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付きで、既定では流れない。

### 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `ledgered_features_return_s4_with_implementation_ledger` | 3 機能で `query_ex` が `S4`・理由なし・`ImplementationLedger`、`query` が `S4`、`check_query_ex` を通る |
| `unprobed_keys_keep_their_values_and_never_report_probe_compile` | 登録の無い鍵は `EXPECTED` の値のまま。全鍵のうち登録の無い鍵は `S3`・`S4` でも `ProbeCompile`・`ImplementationLedger` でもない |
| `probe_device_tests::probe_compile_fails_keeps_the_table_s2` | 全行が通らない device で 3 機能が `S2`・理由なし・`RuntimeApi` |
| `probe_device_tests::probe_compile_fails_for_one_key_keeps_only_that_key_at_s2` | 1 鍵だけ通らない device で、その鍵が `S2`・`RuntimeApi`、ほかの 2 鍵が `S4` |
| `probe_device_tests::capture_failure_does_not_give_s3` | 捕捉の失敗を差し込んだ device で 3 機能が `S0`（理由・根拠なし） |
| `probe_device_tests::family_ceiling_does_not_lift_unlisted_rows` | 世代の上限 0 で 3 機能が表に無い行の値。上限 6 で `SHADER_F16` が `S4`、ほか 2 鍵が表に無い行の値 |
| `probe_device_tests::probe_compiles_once_per_row_in_request_and_queries_add_none` | 差し込みの 8 組で、device を作った後の `probe_compile_calls` が行数（3）で、全鍵の `query`・`query_ex` を 2 回ずつ呼んでも変わらない。具象の device を作る helper は `request_with` と同じ本体 `request_concrete` を呼び、`request_with` の device と 3 機能の値が等しい |
| `probe_device_tests::request_time_and_probed_values_are_printed` | `request` の経過時間（`request_elapsed_us=`）と、3 機能の `level`・`reason`・`evidence` を標準出力に出す。時間の assert は置かない |

### 確かめ方

device を使わない（macOS 以外では 0 件）。

```text
$ cargo test -p fandhe-silicon-contract --all-features --test backend_metal_capability
running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --all-features --lib -- backend_metal::imp::probe_device_tests
running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 1416 filtered out
```

## 完了の条件の確かめ（TASK-182）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-182。ポインタのみ）。

時点のコミット: `c49da94b`。1/4 は `e4ef8d10`、2/4 は `a5bac366`、3/4 は `6dd3161f`。device の要る試験は流していない（`--ignored` は付けていない）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 3 機能の表の行と `S3` を返す規則 | `grep -n -e 'METAL_PROBE_TABLE' -e 'fn metal_probe_apply' -e 'fn metal_capability_with_probe' -e 'METAL_PROBE_PASSED_QUERY' crates/contract/src/backend_metal.rs` | 表 `METAL_PROBE_TABLE` は `FEATURE_SHADER_F16`・`FEATURE_SUBGROUP`・`FEATURE_SHADER_FLOAT32_ATOMIC` の 3 行。規則は `metal_probe_apply`（表の値が `S2` で probe が通った鍵だけ `METAL_PROBE_PASSED_QUERY` = `S3`・理由なし・`ProbeCompile`） |
| 2 | 単体の試験 | `cargo test -p fandhe-silicon-contract --all-features --lib -- backend_metal::capability_tests backend_metal::probe_rule_tests backend_metal::probe_fault_tests`、同じ絞りの `--features backend-metal` | 下の (2)、終了コード 0 |
| 3 | device の要る試験が `ignored` で数えられること | macOS の CI の job のログ（run 48050744296）から試験名と結果だけを抜く。行頭の `#[ignore` を数える | 下の (3) |
| 4 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count`。各 squash の `<squash>^ <squash>` の差 | 下の (4)。差は空 |
| 5 | 依存の差 | `git diff --stat <squash>^ <squash> -- Cargo.lock deps-approved.toml Cargo.toml crates/core 'crates/*/Cargo.toml'`、`make deps-check` | 3 つの squash とも差は空。`make deps-check` は ok |
| 6 | main の push の CI | `git merge-base --is-ancestor`、`gh run view 48050744296` | 下の (6) |

(1) 表の 3 行

```text
feature: FEATURE_SHADER_F16               entry: "fandhe_probe_f16"
feature: FEATURE_SUBGROUP                 entry: "fandhe_probe_subgroup"
feature: FEATURE_SHADER_FLOAT32_ATOMIC    entry: "fandhe_probe_float32_atomic"
```

(2) 単体の試験（`--all-features`、続けて `--features backend-metal`）

```text
running 20 tests
test result: ok. 20 passed; 0 failed; 0 ignored; 0 measured; 1420 filtered out; finished in 0.00s
running 17 tests
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 316 filtered out; finished in 0.00s
```

(3) macOS の CI の job のログ（`backend_metal::` の試験だけ。理由は `ignored, touches the Metal device; run only in a dedicated device session`）

```text
backend_metal::capability_tests::s3_is_returned_only_for_probed_keys_when_s2_holds ... ok
backend_metal::probe_rule_tests::* （7 本）... ok
backend_metal::probe_fault_tests::* （4 本）... ok
backend_metal::imp::probe_device_tests::capture_failure_does_not_give_s3 ... ignored
backend_metal::imp::probe_device_tests::family_ceiling_does_not_lift_unlisted_rows ... ignored
backend_metal::imp::probe_device_tests::probe_compile_fails_for_one_key_keeps_only_that_key_at_s2 ... ignored
backend_metal::imp::probe_device_tests::probe_compile_fails_keeps_the_table_s2 ... ignored
backend_metal::imp::probe_device_tests::probe_compiles_once_per_row_in_request_and_queries_add_none ... ignored
backend_metal::imp::probe_device_tests::request_time_and_probed_values_are_printed ... ignored
Running tests/backend_metal_capability.rs
test result: ok. 0 passed; 0 failed; 5 ignored; 0 measured; 0 filtered out
```

行頭の `#[ignore` の数

| 時点 | `crates/contract/src/backend_metal.rs` | `crates/contract/tests/backend_metal_capability.rs` |
| ---- | -------------------------------------- | --------------------------------------------------- |
| `e4ef8d10^` | 226 | 2 |
| `e4ef8d10` | 226 | 2 |
| `a5bac366` | 226 | 2 |
| `6dd3161f` | 232 | 5 |
| `c49da94b` | 232 | 5 |

3/4 で足した device の試験は 8 本で、`backend_metal.rs` が 6 本（`probe_device_tests`）、`backend_metal_capability.rs` が 2 本（`probed_features_return_s3_with_probe_compile`・`unprobed_keys_keep_their_values_and_never_report_probe_compile`）。`6dd3161f` の表の +3 本のうち 1 本は別タスク（TASK-155）の試験で、この 8 本には含めない。Linux では `--test backend_metal_capability` は 0 本になる。

(4) unsafe の個数の試験（`unsafe` を含む行の数は `backend_metal.rs` で `e4ef8d10^`・`e4ef8d10`・`a5bac366`・`6dd3161f`・`c49da94b` のすべてで 25）

```text
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.09s
```

`crates/contract/tests/backend_metal_unsafe_count.rs`・`crates/contract/tests/common_unsafe_count_samples.rs` の差は、3 つの squash のそれぞれで空。

(6) main の push の CI

```text
git merge-base --is-ancestor e4ef8d10 6dd3161f  -> exit=0
git merge-base --is-ancestor a5bac366 6dd3161f  -> exit=0
{"conclusion":"success","headSha":"6dd3161ff28fb30183f734d81f7d4dfa7d93ef1a","jobs":[
  {"conclusion":"success","name":"make verify (fmt + clippy + test)"},
  {"conclusion":"success","name":"make deny (cargo-deny)"},
  {"conclusion":"success","name":"make verify + build-profiles (macos-latest)"}]}
```
