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
| 試験 | `backend_metal::ledger_rule_tests`。device に触らない | `cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::` |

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
