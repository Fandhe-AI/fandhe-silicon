# CUDA の背後実装の能力の問合せの probe（TASK-184）の所在と本リポの現状

TASK-184 の作業のうち、probe の登録の表と `S3` を返す規則の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-184。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_cuda.rs` の 1 ファイル | `crates/contract/src/backend_cuda.rs` |
| 部品 | `CUDA_PROBE_TABLE`・`CudaProbeRow`・`CudaProbeSnapshot`・`CUDA_PROBE_PASSED_QUERY`・`cuda_probe_apply`・`cuda_capability_with_probe`・`capture_cuda_probe`・`cuda_query_level`・`CudaDevice` の欄 `probe` と試験のビルドの `probe_compile_calls`・`try_probe_row` | `grep -n 'CUDA_PROBE\|CudaProbe\|cuda_probe_apply\|cuda_capability_with_probe\|capture_cuda_probe\|cuda_query_level\|try_probe_row\|probe_compile_calls' crates/contract/src/backend_cuda.rs` |
| cfg | feature `backend-cuda` かつ `not(target_arch = "wasm32")` | `crates/contract/src/lib.rs` |
| 試験 | 同じファイルの `probe_rule_tests` module（device に触らない）と、device の要る試験（`#[ignore]`）の `backend_cuda_capability.rs`・`backend_cuda_capability_insufficient.rs`・lib の `requirement_pipeline_device_tests`・`requirement_dispatch_device_tests` | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::` |

## 登録の表と S3 を返す規則（1/4）

登録の表 `CUDA_PROBE_TABLE` は 3 行で、各行は機能の鍵・CUDA C のソース・入口名を持つ。ソースは `#include` を持たず、入口は `extern "C" __global__`。
3 鍵とも能力の表では `MinComputeCapability` の行を持つ。

| 鍵 | 入口名 | 使う構文 |
| -- | ------ | -------- |
| `FEATURE_SHADER_FLOAT32_ATOMIC` | `fandhe_probe_float32_atomic` | `atomicAdd` |
| `FEATURE_SUBGROUP` | `fandhe_probe_subgroup` | `__shfl_sync`・`__ballot_sync` |
| `FEATURE_SUBGROUP_BARRIER` | `fandhe_probe_subgroup_barrier` | `__syncwarp` |

振る舞い:

- `cuda_probe_apply(base, probe, feature)`: `base` の段階が `S2` で、`probe` が `Some` かつその鍵の行が通っているときだけ、`CUDA_PROBE_PASSED_QUERY`（`S3`・理由なし・根拠 `ProbeCompile`）を返す。ほかは `base` のまま。
- `cuda_capability_with_probe(snapshot, probe, feature)`: `cuda_capability_of` の値に `cuda_probe_apply` を重ねる。下位の API を呼ばない。
- `CudaProbeSnapshot::passed(feature)`: 登録の無い鍵は `false`。
- `capture_cuda_probe(snapshot, nvrtc, try_row)`: `nvrtc_version_gate` が通らなければ `try_row` を呼ばずに `None`。通れば表の行の順に見て、表の戻りが `S2` の行だけ `try_row(行, compute capability)` を呼ぶ。`S2` でない行は通らなかったことになる。

試験（`probe_rule_tests`）:

| 試験 | 確かめること |
| ---- | ------------ |
| `the_probe_table_has_three_distinct_listed_keys_with_threshold_rows` | 3 行・鍵が重ならない・鍵の一覧にある・能力の表の行が `MinComputeCapability` |
| `the_probe_sources_name_their_entry_and_use_the_feature_syntax` | 入口名・`extern "C"`・`__global__`・`#include` 無し・機能の構文・入口名が重ならない |
| `the_rule_returns_s3_only_for_a_passed_row_on_an_s2_base` | compute capability 5 通り × probe 3 通り × 3 鍵の期待の表 |
| `a_single_failed_row_keeps_only_its_key_at_s2` | 1 行だけ通らないとき、その鍵だけが `S2`・`RuntimeApi` |
| `unregistered_keys_keep_the_table_value` | 登録の無い鍵は全行が通っても `cuda_capability_of` の値 |
| `the_rule_does_not_override_a_non_s2_base` | `S0`・`S1`・`Unsupported` を上書きしない |
| `the_probed_values_pass_the_common_rules` | 重ねた値が `check_query` を通る（feature `test-support`） |
| `capture_does_not_probe_without_a_usable_nvrtc` | NVRTC が使えない 3 通りで `None`・`try_row` の呼び出し 0 回 |
| `capture_tries_each_row_in_table_order_on_an_s2_device` | 行の順に 3 回・1 行だけ `false` の結果 |
| `capture_skips_every_row_below_the_compute_capability_threshold` | 7.4 で呼び出し 0 回・全行が通らない |

## request の中の probe と接続（2/4）

`open_device_with` は NVRTC の版を保持した後、`capture_cuda_probe` を実の `try_probe_row` で 1 回呼び、結果を `CudaDevice` の欄 `probe` に保つ。probe の失敗は `request` を失敗させない。

- 試す順: `nvrtc_version_gate` → 表の戻りが `S2` の行だけ `compile_cuda_c` → `bind_to_thread` → `load_module` → `load_function`。
- module と function はその場で捨てる。パイプラインの表には登録しない。
- `compile_with_nvrtc` を通らないので、`nvrtc_calls`・`pipeline_driver_calls` は増えない。試験のビルドでは `probe_compile_calls` が `try_probe_row` の呼び出しを数える。
- `query` は `cuda_query_level`、`query_ex` は `cuda_capability_with_probe` で、保った `probe` を読むだけ。下位の API を呼ばない。

試験:

| 試験 | 確かめること |
| ---- | ------------ |
| `device_query_bodies_follow_the_probe_rule`（`probe_rule_tests`） | `cuda_query_level` が `cuda_capability_with_probe` の段階と一致する。9.0 で probe が全て通れば 3 鍵が `S3`、`probe` が `None` なら `S2` |
| `rows_follow_the_compute_capability_and_the_attribute`（device の要る試験） | 7.5 以上で 3 鍵が `S3`・`ProbeCompile` か `S2`・`RuntimeApi`（NVRTC が使えない環境）、ほかの 2 鍵は `S2`。未満は `Unsupported` |
| `probe_rows_return_s3_when_the_probe_passes`（同。NVRTC と 7.5 以上が前提） | 3 鍵の `query_ex` が `S3`・理由なし・`ProbeCompile`、`query` が `S3` |
| `a_simulated_shortage_names_the_feature_and_both_levels_over_the_cuda_device`（同） | `FEATURE_SHADER_FLOAT32_ATOMIC` の device の問合せが模擬の前後で同じ段階（実測値から作る） |
| `create_pipeline_with_requirements_returns_a_shortage_without_compiling`（同） | `S4` を要る印で `required: S4`・`actual` は device の問合せの実測値の不足 |
| `dispatch_ex_rechecks_the_pipeline_requirements_before_recording`（同） | 実測値に依らず通る |

## device の試験（3/4）

どれも `#[ignore]` を付け、compute capability 7.5 以上の device を前提にする。`probe_rows_return_s3_when_the_probe_passes` の理由文は `requires a CUDA device with NVRTC and compute capability 7.5 or later`、ほかは `requires a CUDA device`。`probe_rows_return_s3_when_the_probe_passes`・`request_probes_each_row_once_and_queries_do_not_probe_again`・`the_probe_leaves_the_create_pipeline_counts_alone` は NVRTC が使えることも前提にする（使えないと `probe_compile_calls` が 0 になり、`create_pipeline` も失敗する）。

| 試験 | 置き場 | 確かめること |
| ---- | ------ | ------------ |
| `probe_rows_return_s3_when_the_probe_passes` | `crates/contract/tests/backend_cuda_capability.rs` | 3 鍵の `query_ex` が `S3`・理由なし・`ProbeCompile`、`query` が `S3`、`check_query_ex` が通って同じ値 |
| `unregistered_keys_do_not_return_s3_over_the_device` | 同 | 登録の無い鍵（名指しの 3 鍵と、一覧のうち 3 機能の鍵を除く全鍵）が `S3` でない |
| `a_device_without_a_usable_nvrtc_keeps_the_probe_keys_at_s2` | `backend_cuda.rs` の `probe_device_tests` | NVRTC の版の照らしが通らない 3 通りで `probe` が `None`・3 鍵が `S2`・`RuntimeApi`・`probe_compile_calls` が 0 |
| `a_single_failed_probe_row_keeps_only_its_key_at_s2` | 同 | 1 行だけ通らない結果で、その鍵だけが `S2`・`RuntimeApi`、ほかの 2 鍵が `S3` |
| `request_probes_each_row_once_and_queries_do_not_probe_again` | 同 | request の直後に `probe_compile_calls` が 3・`nvrtc_calls` と `pipeline_driver_calls` が 0。`query`・`query_ex` を繰り返しても変わらない |
| `the_probe_leaves_the_create_pipeline_counts_alone` | 同 | `CudaC` の `create_pipeline` の後に `nvrtc_calls` が 1・`probe_compile_calls` が 3・パイプラインの表が 1 件 |
| `request_time_and_probe_key_values_are_printed` | 同 | request の経過時間と 3 鍵の値を 1 行ずつ出す（しきい値なし） |

device を使わない確かめ（ignored として数えられ、型検査も通る）:

- `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::probe_device_tests`
- `cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --test backend_cuda_capability`
