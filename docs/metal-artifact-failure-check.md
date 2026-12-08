# Metal の背後実装の MSL のコンパイルの失敗と無い入口名の返し（TASK-489）の所在と本リポの現状

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。対象は TASK-489。

## 所在

| 項目 | 場所 | 確かめ方 |
| ---- | ---- | -------- |
| 試験ファイル | `crates/contract/tests/backend_metal_artifact_failure_check.rs` | `git grep -n "outcome_name" -- crates/contract/tests` |
| `[[test]]` の節 | `crates/contract/Cargo.toml`（`required-features = ["backend-metal"]`） | `git grep -n -A2 "backend_metal_artifact_failure_check" -- crates/contract/Cargo.toml` |
| cfg | `target_os = "macos"`（それ以外では 0 件） | ファイル先頭の `#![cfg(...)]` |
| ignore の理由 | `touches the Metal device; run only in a dedicated device session` | `git grep -n "touches the Metal device" -- crates/contract/tests/backend_metal_artifact_failure_check.rs` |
| MSL のコンパイルと入口名の探し | `compile_function` | `git grep -n "fn compile_function" -- crates/contract/src` |
| パイプライン状態の作成 | `create_pipeline`・`create_pipeline_with_requirements`・`reflect_function` | `git grep -n "fn create_pipeline\|fn reflect_function" -- crates/contract/src/backend_metal.rs` |

## 返る値

`compute()` の 4 つの作成の入口（`create_pipeline`・`create_pipeline_checked`・`create_pipeline_with_requirements`・`create_pipeline_checked_with_requirements`）は、同じ入力に同じ値を返す。

| 入力 | `kind` | `reason` |
| ---- | ------ | -------- |
| 文法の誤った MSL | `msl` | `MSL compilation failed: <Metal の説明文>` |
| 正しい MSL と、無い入口名 | `msl` | ``entry point `<名前>` was not found in the MSL source`` |

パイプライン状態の作成が失敗したときは、`kind` が `compute-pipeline`、`reason` が `pipeline state creation failed: <説明文>` の形で返る。

## 診断の文言の渡り方

Metal の説明文（`NSError` の `localizedDescription`）は `reason` の文字列に載るだけである。`ComputeOps` に診断の一覧を返すメソッドは無い。

## 試験

結果の名前の部品 `outcome_name` は、次の 4 通りに写す。

| 結果 | 名前 |
| ---- | ---- |
| `Ok` | `ok` |
| `ArtifactRejected` の `kind` が `msl` | `msl` |
| `ArtifactRejected` の `kind` が `compute-pipeline` | `compute-pipeline` |
| それ以外 | `other` |

- device の要らない試験 `outcome_name_maps_each_result_shape` が、4 通りと `render-pipeline`・`InvalidArgument` を照らす。
- device の要る試験 `a_broken_msl_and_a_missing_entry_are_rejected_with_the_msl_kind_by_every_compute_entry` は、4 つの入口 × 2 つの入力で上の表の値を照らす。壊れた MSL は `reason` の頭と空でない説明文を、無い入口名は `reason` の全文を照らす。最後に同じ device で正しい kernel が受け付けられ、その番号が拒否を起こさなかった別の device の最初の番号と等しい（拒否が番号を消費しない）ことを照らす。

## パイプライン状態の作成が失敗しうる入力の候補（2/3）

MSL のコンパイルは通り、パイプライン状態の作成だけが失敗しうる入力を、1 候補 1 本の device の要る試験で `create_pipeline` に渡す。

| 候補名 | 試験名 | 入力の MSL の要点 | 入口名 |
| ------ | ------ | ----------------- | ------ |
| `threadgroup_memory_over_the_limit` | `candidate_threadgroup_memory_over_the_limit` | `threadgroup float big[16384];`（64 KiB）を持つ kernel | `k` |
| `max_total_threads_over_the_limit` | `candidate_max_total_threads_over_the_limit` | `[[max_total_threads_per_threadgroup(4096)]]` を付けた kernel | `k` |
| `vertex_function_as_compute_entry` | `candidate_vertex_function_as_compute_entry` | 頂点関数 `v` を compute の入口に指す | `v` |

### 出力の行の形

各試験は結果を `outcome_name` で名前にし、標準出力に次の 1 行だけを書く。

```text
candidate=<候補名> outcome=<名前>
```

`<名前>` は `ok`・`msl`・`compute-pipeline`・`other` のどれか。試験は名前が `ok`・`msl`・`compute-pipeline` のどれかであることだけを照らし、`other` なら失敗する。

### 1 候補ずつ流す

通った試験の出力は捕捉されるので `--nocapture` を付ける。

```text
cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_artifact_failure_check -- --ignored --nocapture --exact <試験名>
```

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_artifact_failure_check
```

macOS 以外では 0 件になる。macOS では部品の試験が流れ、device の要る試験は ignored になる。
