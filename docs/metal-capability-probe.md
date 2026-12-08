# Metal の背後実装の能力の問合せの probe（TASK-182）の所在と本リポの現状

Metal の背後実装の能力の問合せのうち、3 機能の probe の登録の表と `S3` を返す純粋な規則の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。能力の表と問合せは [metal-capability-query](metal-capability-query.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-182。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 登録の表 | `crates/contract/src/backend_metal.rs` の `METAL_PROBE_TABLE`（行の型 `MetalProbeRow`・行数 `METAL_PROBE_COUNT`・ソースの定数 `METAL_PROBE_SOURCE_*`） | `grep -n -e 'METAL_PROBE_TABLE' -e 'struct MetalProbeRow' crates/contract/src/backend_metal.rs` |
| 結果の型 | `MetalProbeSnapshot`（登録の表の行の順に「通ったか」を持つ。`passed(feature)` は登録の無い鍵で `false`） | `grep -n 'struct MetalProbeSnapshot' crates/contract/src/backend_metal.rs` |
| 規則の関数 | `metal_probe_apply`・`metal_capability_with_probe`・定数 `METAL_PROBE_PASSED_QUERY`。下位の API を呼ばない純粋な関数 | `grep -n -e 'fn metal_probe_apply' -e 'fn metal_capability_with_probe' crates/contract/src/backend_metal.rs` |
| 試験 | `backend_metal::capability_tests`（置き換えた 1 本）と `backend_metal::probe_rule_tests`。device に触らない | `cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::` |

絞った形は `cargo test -p fandhe-silicon-contract --all-features --lib -- backend_metal::capability_tests backend_metal::probe_rule_tests`。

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
