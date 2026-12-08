# Metal の背後実装の能力の問合せの実装台帳（TASK-147）の所在と本リポの現状

Metal の背後実装の能力の問合せのうち、実装台帳の表・`S4` を返す純粋な規則・試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。probe の規則は [metal-capability-probe](metal-capability-probe.md)、能力の表と問合せは [metal-capability-query](metal-capability-query.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-147。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 台帳の表 | `crates/contract/src/backend_metal.rs` の `METAL_LEDGER_TABLE`（行の型 `MetalLedgerRow`） | `grep -n -e 'METAL_LEDGER_TABLE' -e 'struct MetalLedgerRow' crates/contract/src/backend_metal.rs` |
| 値 | `METAL_LEDGER_QUERY`（`S4`・理由なし・根拠 `ImplementationLedger`） | `grep -n 'const METAL_LEDGER_QUERY' crates/contract/src/backend_metal.rs` |
| 規則の関数 | `metal_ledger_gate`・`metal_ledger_apply_rows`・`metal_ledger_apply`・`metal_capability_with_ledger`。下位の API を呼ばない純粋な関数 | `grep -n 'fn metal_ledger_\|fn metal_capability_with_ledger' crates/contract/src/backend_metal.rs` |
| 試験の名前の在り処 | 台帳の名前は `crates/contract/src/metal_native_kernel_device_tests.rs` の `NativeKernelRoute::Native` の試験の名前 | `grep -n 'NativeKernelRoute::Native' crates/contract/src/metal_native_kernel_device_tests.rs` |
| 試験 | `backend_metal::ledger_rule_tests`。device に触らない。device の要る試験は `backend_metal::imp::ledger_device_tests` と `crates/contract/tests/backend_metal_capability.rs`（`#[ignore]` 付き） | `cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::` |

絞った形は `cargo test -p fandhe-silicon-contract --all-features --lib -- backend_metal::ledger_rule_tests`。

## 台帳の表と S4 を返す規則（1/3）

### 台帳の表

行の順は `METAL_PROBE_TABLE` と同じで、どの feature でも同じ表になる（`cfg` を付けない）。

| 鍵 | 試験の名前 |
| -- | ---------- |
| `FEATURE_SHADER_F16` | `f16_fma_native_output_shape` |
| `FEATURE_SUBGROUP` | `subgroup_sum_u32_native_output_shape`・`subgroup_sum_f32_native_output_shape` |
| `FEATURE_SHADER_FLOAT32_ATOMIC` | `atomic_add_native_m1_output_shape`・`atomic_add_native_m64_output_shape`・`atomic_add_native_m4096_output_shape` |

### 関門と規則

`metal_capability_with_ledger(snapshot, probe, feature)` は `metal_capability_with_probe(snapshot, probe, feature)` の値 `base` に `metal_ledger_apply` を当てる。`metal_ledger_apply_rows(rows, base, feature)` は、`rows` に `feature` の行があり、`metal_ledger_gate` が成り立つときだけ `METAL_LEDGER_QUERY` を返し、ほかは `base` をそのまま返す。

| `feature` | `metal_ledger_gate` が成り立つ `base` |
| --------- | ------------------------------------- |
| `METAL_PROBE_TABLE` の鍵 | `S3` で根拠が `ProbeCompile` |
| それ以外の鍵 | `S2` |

| `base` | 行 | 戻り |
| ------ | -- | ---- |
| 関門が成り立つ | 台帳の行がある | `S4`・理由なし・根拠 `ImplementationLedger`（`METAL_LEDGER_QUERY`） |
| 関門が成り立つ | 台帳の行が無い | `base` のまま |
| 関門が成り立たない（`S0`・`S1`・`S2`・`Unsupported`〔`Unlisted` を含む〕など） | どれでも | `base` のまま |

`metal_capability_of`・`metal_probe_apply`・`metal_capability_with_probe` の署名と値は変えていない。

### 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `table_has_three_distinct_keys_matching_the_probe_table` | 3 行・鍵が重ならない・鍵の集合が `METAL_PROBE_TABLE` と同じ・鍵が `FEATURE_QUERY_KEYS` にある・各行の `tests` が空でなく名前が重ならない |
| `every_ledger_test_name_occurs_in_the_device_tests` | 各名前が `metal_native_kernel_device_tests.rs` に識別子として（前後が識別子の文字でなく）現れる |
| `name_check_detects_a_missing_or_partial_name` | 現れない名前・名前の一部だけが現れる行を合成して、名前の確かめが外れを検出する |
| `rule_matches_the_expected_table_for_every_capture_and_probe` | 捕捉 5 つ（失敗・family なし・世代 1・6・9）× probe 3 通り（`None`・全行が通らない・全行が通った）× 台帳の 3 鍵を、リテラルの期待の表と照らす |
| `one_failed_probe_row_leaves_only_that_key_at_s2` | 1 行だけ通らないとき、その鍵だけが `S2`・`RuntimeApi`、ほかは `S4` |
| `gate_for_a_key_outside_the_probe_table_is_s2` | 合成の行の鍵（`METAL_PROBE_TABLE` に無い鍵）では `S2` だけが `S4` になり、ほかの `base` は変わらない。行の無い鍵は `S2` でも変わらない |
| `gate_for_a_probe_registered_key_is_s3_with_probe_evidence` | 登録の鍵では `S3`・`ProbeCompile` だけが `S4` になり、ほかの `base` は変わらない |
| `keys_outside_the_ledger_follow_the_probe_layer` | 台帳に無い鍵は全行が通った probe でも `metal_capability_with_probe` の戻りのまま |
| `only_ledger_keys_differ_from_the_probe_layer` | 全鍵・全捕捉・全 probe で戻りが `metal_capability_with_probe` と違う組は台帳の 3 鍵だけで、`S3`・`ProbeCompile` が `S4`・`ImplementationLedger` になる組が 1 つ以上ある |
| `returned_values_pass_the_common_checks`（feature `test-support`） | 全鍵 × 捕捉 5 つ × probe 3 通りの戻りが `check_query` を通る |
| `native_kernel_op_features_are_ledger_keys`（feature `native-blocking-wait`） | `NativeKernelOp` の 4 値の `feature()` がすべて台帳の鍵 |

## query・query_ex への接続と device の試験（2/3）

device の `query_ex` は `metal_capability_with_ledger(capabilities, probe, feature)` を返し、`query` はその段階。作るときに保った probe の結果と台帳だけから答え、下位の API を呼ばない。

### device の値

| 条件 | 3 機能の値 |
| ---- | ---------- |
| 既定 | `S4`・理由なし・`ImplementationLedger` |
| 全行の probe が通らない | `S2`・`RuntimeApi` |
| 1 行の probe が通らない | その鍵だけ `S2` |
| 捕捉の失敗 | `S0` |
| 世代の上限 0 | `UNLISTED_FEATURE_QUERY` |
| 世代の上限 6 | `SHADER_F16` だけ `S4` |

全鍵のうち `S4` を返すのは台帳の 3 鍵だけ。

### device の要る試験

どれも `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付きで、`--ignored` を付けないと流れない。macOS 以外では `backend_metal_capability.rs` は 0 件。

| 試験 | 確かめること |
| ---- | ------------ |
| `ledger_device_tests::only_ledger_keys_return_s4_with_implementation_ledger` | 既定で `S4` の鍵が台帳の 3 鍵と一致し、値が `METAL_LEDGER_QUERY`。ほかの鍵は `S4`・`ImplementationLedger` でない |
| `ledger_device_tests::probe_compile_fails_gives_no_s4` | 全行が通らない device で `S4` の鍵が無く、3 機能が `S2` |
| `ledger_device_tests::probe_compile_fails_for_one_key_drops_only_that_key_from_s4` | 1 鍵が通らない device で、その鍵だけが `S4` から外れ `S2` |
| `ledger_device_tests::capture_failure_gives_no_s4` | 捕捉の失敗で `S4` の鍵が無く、3 機能が `S0` |
| `ledger_device_tests::family_ceiling_limits_s4` | 上限 0 で `S4` が無く、上限 6 で `SHADER_F16` だけが `S4` |
| `ledger_device_tests::queries_add_no_compile_calls` | `query`・`query_ex` を呼んでもコンパイルの呼び出しが増えない |
| `ledger_device_tests::every_key_passes_the_common_rules`（feature `test-support`） | 全鍵の `query_ex` が `check_query` を通る |
| `ledger_device_tests::ledger_values_are_printed` | 3 機能の `level`・`reason`・`evidence` を標準出力に出す |
| `backend_metal_capability.rs` の `ledgered_features_return_s4_with_implementation_ledger` | 3 機能で `query_ex` が `S4`・`ImplementationLedger`、`query` が `S4`、`check_query_ex` を通る |
| 同 `only_ledger_keys_return_s4_over_the_public_api` | 公開の口で `S4` の鍵が台帳の 3 鍵だけ |

device の値を述べる期待は `EXPECTED` の 3 行、`probe_device_tests` の 2 本、`family_no_device_tests` の 1 本に置く。確かめ方は `cargo test -p fandhe-silicon-contract --all-features --lib -- backend_metal::` で、Linux では device の試験は 0 件。

## 完了の条件の確かめ（TASK-147）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-147。ポインタのみ）。

時点のコミット: `1c083365`。1/3 は `0aef8f97`、2/3 は `12746c9b`。device の要る試験は流していない（`--ignored` は付けていない）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 3 機能の台帳の行と `S4` の規則 | `grep -n -e 'METAL_LEDGER_TABLE' -e 'struct MetalLedgerRow' -e 'const METAL_LEDGER_QUERY' -e 'fn metal_ledger_' -e 'fn metal_capability_with_ledger' crates/contract/src/backend_metal.rs` | 表 `METAL_LEDGER_TABLE` は `FEATURE_SHADER_F16`・`FEATURE_SUBGROUP`・`FEATURE_SHADER_FLOAT32_ATOMIC` の 3 行。規則は `metal_ledger_apply_rows`（`metal_ledger_gate` が成り立つ鍵だけ `METAL_LEDGER_QUERY` = `S4`・理由なし・`ImplementationLedger`）。`impl Capabilities for MetalDevice` の `query_ex` が `metal_capability_with_ledger` を呼ぶ |
| 2 | 単体の試験 | `cargo test -p fandhe-silicon-contract --all-features --lib -- backend_metal::ledger_rule_tests`、同じ絞りの `--features backend-metal` | 下の (2)、終了コード 0 |
| 3 | device の要る試験が `ignored` で数えられること | macOS の CI の job のログ（run 48084118353）から試験名と結果だけを抜く。行頭の `#[ignore` を数える | 下の (3) |
| 4 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count`。各 squash の `<squash>^ <squash>` の差 | 下の (4)。差は空 |
| 5 | 依存の差 | `git diff --stat <squash>^ <squash> -- Cargo.lock deps-approved.toml Cargo.toml crates/core 'crates/*/Cargo.toml'`、`make deps-check` | 2 つの squash とも差は空。`make deps-check` は ok |
| 6 | main の push の CI | `git merge-base --is-ancestor`、`gh run view 48084118353` | 下の (6) |

(1) 表の 3 行

```text
feature: FEATURE_SHADER_F16               tests: f16_fma_native_output_shape
feature: FEATURE_SUBGROUP                 tests: subgroup_sum_u32_native_output_shape, subgroup_sum_f32_native_output_shape
feature: FEATURE_SHADER_FLOAT32_ATOMIC    tests: atomic_add_native_m1_output_shape, atomic_add_native_m64_output_shape, atomic_add_native_m4096_output_shape
```

(2) 単体の試験（`--all-features`、続けて `--features backend-metal`）

```text
running 11 tests
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 1487 filtered out; finished in 0.00s
running 9 tests
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 340 filtered out; finished in 0.00s
```

(3) macOS の CI の job のログ（`backend_metal::` と `tests/backend_metal_capability.rs` の試験だけ。理由は `ignored, touches the Metal device; run only in a dedicated device session`）

```text
backend_metal::ledger_rule_tests::* （11 本）... ok
backend_metal::imp::ledger_device_tests::capture_failure_gives_no_s4 ... ignored
backend_metal::imp::ledger_device_tests::every_key_passes_the_common_rules ... ignored
backend_metal::imp::ledger_device_tests::family_ceiling_limits_s4 ... ignored
backend_metal::imp::ledger_device_tests::ledger_values_are_printed ... ignored
backend_metal::imp::ledger_device_tests::only_ledger_keys_return_s4_with_implementation_ledger ... ignored
backend_metal::imp::ledger_device_tests::probe_compile_fails_for_one_key_drops_only_that_key_from_s4 ... ignored
backend_metal::imp::ledger_device_tests::probe_compile_fails_gives_no_s4 ... ignored
backend_metal::imp::ledger_device_tests::queries_add_no_compile_calls ... ignored
Running tests/backend_metal_capability.rs
test result: ok. 0 passed; 0 failed; 6 ignored; 0 measured; 0 filtered out
```

行頭の `#[ignore` の数

| 時点 | `crates/contract/src/backend_metal.rs` | `crates/contract/tests/backend_metal_capability.rs` |
| ---- | -------------------------------------- | --------------------------------------------------- |
| `0aef8f97^` | 234 | 5 |
| `0aef8f97` | 234 | 5 |
| `12746c9b^` | 234 | 5 |
| `12746c9b` | 242 | 6 |
| `1c083365` | 242 | 6 |

2/3 で足した device の要る試験は 9 本で、`backend_metal.rs` が 8 本（`ledger_device_tests`）、`backend_metal_capability.rs` が 1 本（`only_ledger_keys_return_s4_over_the_public_api`）。`ledgered_features_return_s4_with_implementation_ledger` は既存の試験の名前の置き換えで、本数は増えない。1/3 は device の要る試験を足していない。

(4) unsafe の個数の試験（`unsafe` を含む行の数は `backend_metal.rs` で `0aef8f97^`・`0aef8f97`・`12746c9b^`・`12746c9b`・`1c083365` のすべてで 25）

```text
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s
```

`crates/contract/tests/backend_metal_unsafe_count.rs`・`crates/contract/tests/common_unsafe_count_samples.rs` の差は、2 つの squash のそれぞれで空。

(6) main の push の CI

```text
git merge-base --is-ancestor 0aef8f97 5076d4ee  -> exit=0
git merge-base --is-ancestor 12746c9b 5076d4ee  -> exit=0
{"conclusion":"success","headSha":"5076d4eea94d53f2eb6a607dcd22e819c547dccd","jobs":[
  {"conclusion":"success","name":"make verify (fmt + clippy + test)"},
  {"conclusion":"success","name":"make deny (cargo-deny)"},
  {"conclusion":"success","name":"make verify + build-profiles (macos-latest)"}]}
```
