# 実行時の検査の指定と選択つきの WGSL の入力（TASK-1684）の所在と本リポの現状

WGSL から作る生成物に入れる実行時の検査の指定と、それを運ぶ入力の種類の所在と、本リポの現状の事実を置く。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1684。ポインタのみ）。
本書の事実は、本リポのコードと下の「確かめ方」のコマンドの出力から書いている。

## 所在

| 項目 | 値 |
| ---- | -- |
| 型と検査 | `crates/core/src/shader_runtime_checks.rs`（公開のパスは `fandhe_silicon_core::shader_runtime_checks`。feature の条件なし） |
| 入力の種類 | `crates/core/src/execution.rs` の `PipelineInput::WgslWithOptions` |
| 種類の列挙と関門 | `crates/core/src/pipeline_input_kind.rs`（`docs/pipeline-input-kinds.md`） |

## 型（1/2）

| 名前 | 内容 |
| ---- | ---- |
| `ShaderRuntimeChecks` | 範囲の検査とループの打ち切りの 2 つの有無。欄は非公開で、`checked`・`with_bounds_checks`・`with_loop_bounding` で作り、`bounds_checks`・`loop_bounding` で読む。既定は 2 つともあり |
| `WgslOptions` | `runtime_checks` の 1 欄。`#[non_exhaustive]`。`new`・`with_runtime_checks` で作る |
| `PipelineInput::WgslWithOptions` | `source`・`entry_point`・`options: WgslOptions` |
| `__backend_check_wgsl_options` | `#[doc(hidden)]`。`WgslWithOptions` を受ける背後実装が、変換と下位の API の前に呼ぶ |

- 範囲の検査なしの意味: 束縛した範囲を超えるアクセスの、読み取りの値と書き込みの行き先は決めない（未定義の値）。束縛した範囲の外へは届かないことを、この種類を受ける背後実装が生成物の中で保つ。保てない背後実装は受けない
- ループの打ち切りの意味: 終わらないループがあっても範囲の検査が消えないことだけを言う。時間内に終わることは約束せず、同じプロセスで走らせた終わらないループを止める仕組みも持たない
- `CacheKey` の `bounds_checked` には `bounds_checks()` の値を入れる。ループの打ち切りの有無はキーに入れない

## 作成の答え

| 場合 | 答え |
| ---- | ---- |
| `Metal`・`Vulkan`・`Cuda`・`Dx12Compute` に渡す | 選択によらず `Unsupported { op: "create_pipeline", backend }`（受け付けの表に `WgslWithOptions` が無い） |
| この種類を受ける device（いまは試験用の `StubDevice` だけ）に、ループの打ち切りなしで渡す | `InvalidCombination`。理由にソースと入口名を載せない |
| 同じ device に、ループの打ち切りありで渡す | 範囲の検査の有無によらず `Ok`（`StubDevice` はシェーダーを走らせない） |

## 対応するテスト

`crates/core/tests/shader_runtime_checks.rs`（8 本。`required-features` は `test-support`。描画の 1 本は `graphics` も要る）

| 名前 | 確かめること |
| ---- | ------------ |
| `the_default_has_both_checks` | 既定の値 |
| `the_four_values_are_distinct` | 2 つの有無の 4 組 |
| `disabling_loop_bounding_is_the_only_rejected_option` | 選択の検査の 4 組 |
| `every_backend_table_refuses_the_input_whatever_the_options_are` | 4 つの `BackendKind` × 4 組 |
| `a_device_that_accepts_the_input_still_refuses_unbounded_loops` | compute の 3 つの作成 × 4 組と、拒否が通し番号を進めないこと |
| `render_pipelines_refuse_unbounded_loops_in_either_stage` | 描画の 4 つの作成 × 2 段の組 |
| `the_bounds_checks_flag_separates_cache_keys` | キーの `bounds_checked` |
| `a_refusal_shows_neither_the_source_nor_the_entry_point` | 拒否の理由の文 |

契約の crate の 3 つの背後実装の分類の関数は、知らない種類を `Unsupported` にする腕を持ち、`WgslWithOptions` もそこへ入る（`crates/contract/src/` の `classify_pipeline_input`）。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support,graphics --test shader_runtime_checks
cargo test -p fandhe-silicon-core --doc shader_runtime_checks
cargo test -p fandhe-silicon-core --features test-support --test pipeline_input_gate
```
