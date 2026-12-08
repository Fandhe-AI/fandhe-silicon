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

## 完了の条件の確かめ（TASK-184）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-184。ポインタのみ）。

時点のコミット: `1c083365`（コマンドを流したコミット。CI の run の SHA とは別）。

`docs/spec` の gitlink: `c4ee3ed818c59c8c453ffd15c8642bbc4910c2cb`（`git ls-tree origin/main docs/spec`）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | probe の登録の表が 3 行・3 鍵で、`S3` を返す規則が `S2` の行で probe が通ったときだけ | `grep -n CUDA_PROBE_TABLE crates/contract/src/backend_cuda.rs` と `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::probe_rule_tests` | 表は `[CudaProbeRow; 3]`（`FEATURE_SHADER_FLOAT32_ATOMIC`・`FEATURE_SUBGROUP`・`FEATURE_SUBGROUP_BARRIER`）。表と規則の試験は `ok` |
| 2 | 単体試験の結果 | 上の試験を `--features backend-cuda` と `--features backend-cuda,test-support` で流す | 10 passed と 11 passed（`the_probed_values_pass_the_common_rules` は `test-support` のときだけ）。どちらも 0 failed、終了コード 0 |
| 3 | device の要る試験が ignored として数えられる（`--ignored` は付けていない） | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::probe_device_tests` と `cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --test backend_cuda_capability` | 5 ignored・0 failed と 5 ignored・0 failed |
| 4 | unsafe の個数テストが変わらない | `cargo test -p fandhe-silicon-contract --test backend_cuda_unsafe_count` と、3 つの squash それぞれの `git diff --stat <sha>^..<sha> -- crates/contract/tests/backend_cuda_unsafe_count.rs crates/contract/tests/common_unsafe_count_samples.rs` | 1 passed。差は 3 つとも空 |
| 5 | 依存の差が無い | 3 つの squash（`a22d9fa2`・`33230ef9`・`06198945`）それぞれの `git diff --stat <sha>^..<sha> -- Cargo.lock deps-approved.toml Cargo.toml 'crates/*/Cargo.toml'` と `make deps-check` | 差は 3 つとも空。`make deps-check` は終了コード 0 |
| 6 | device の試験を含む main の push の CI | `gh run view 48084118353 --json conclusion,headSha,jobs` と `git merge-base --is-ancestor 06198945 5076d4ee` | conclusion は `success`、headSha は `5076d4eea94d53f2eb6a607dcd22e819c547dccd`。ジョブは全て `success`（`ci-complete` を含む。`PR title` のみ `skipped`）。`06198945` は headSha の祖先 |

### 1・2・3: 試験の出力

```text
running 10 tests
test backend_cuda::probe_rule_tests::a_single_failed_row_keeps_only_its_key_at_s2 ... ok
test backend_cuda::probe_rule_tests::capture_does_not_probe_without_a_usable_nvrtc ... ok
test backend_cuda::probe_rule_tests::capture_skips_every_row_below_the_compute_capability_threshold ... ok
test backend_cuda::probe_rule_tests::capture_tries_each_row_in_table_order_on_an_s2_device ... ok
test backend_cuda::probe_rule_tests::the_probe_sources_name_their_entry_and_use_the_feature_syntax ... ok
test backend_cuda::probe_rule_tests::the_probe_table_has_three_distinct_listed_keys_with_threshold_rows ... ok
test backend_cuda::probe_rule_tests::the_rule_does_not_override_a_non_s2_base ... ok
test backend_cuda::probe_rule_tests::the_rule_returns_s3_only_for_a_passed_row_on_an_s2_base ... ok
test backend_cuda::probe_rule_tests::device_query_bodies_follow_the_probe_rule ... ok
test backend_cuda::probe_rule_tests::unregistered_keys_keep_the_table_value ... ok
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 322 filtered out
```

```text
(--features backend-cuda,test-support)
test backend_cuda::probe_rule_tests::the_probed_values_pass_the_common_rules ... ok
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 360 filtered out
```

```text
(probe_device_tests)
test backend_cuda::probe_device_tests::a_device_without_a_usable_nvrtc_keeps_the_probe_keys_at_s2 ... ignored, requires a CUDA device
test backend_cuda::probe_device_tests::a_single_failed_probe_row_keeps_only_its_key_at_s2 ... ignored, requires a CUDA device
test backend_cuda::probe_device_tests::request_probes_each_row_once_and_queries_do_not_probe_again ... ignored, requires a CUDA device
test backend_cuda::probe_device_tests::request_time_and_probe_key_values_are_printed ... ignored, requires a CUDA device
test backend_cuda::probe_device_tests::the_probe_leaves_the_create_pipeline_counts_alone ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 5 ignored; 0 measured; 327 filtered out
```

```text
(--test backend_cuda_capability)
test every_key_passes_the_common_rules_without_s0 ... ignored, requires a CUDA device
test probe_rows_return_s3_when_the_probe_passes ... ignored, requires a CUDA device with NVRTC and compute capability 7.5 or later
test rows_follow_the_compute_capability_and_the_attribute ... ignored, requires a CUDA device
test unregistered_keys_do_not_return_s3_over_the_device ... ignored, requires a CUDA device
test webgpu_ports_return_the_unsupported_value_over_the_device ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 5 ignored; 0 measured; 0 filtered out
```

### 4・5: unsafe の個数と依存

```text
test backend_cuda_unsafe_count_matches_expected ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
```

### 6: main の push の CI

```text
run 48084118353  conclusion: success  headSha: 5076d4eea94d53f2eb6a607dcd22e819c547dccd
make check (editorconfig-checker + shellcheck) success
make verify (fmt + clippy + test) success
make deny (cargo-deny) success
make verify + build-profiles (macos-latest) success
ci-complete success
```
