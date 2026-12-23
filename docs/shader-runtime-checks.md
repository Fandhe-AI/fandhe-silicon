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

## 完了の条件の確かめ（2/2）

TASK-1684 の 1/2（`738b74bc`）が足した型・関数・試験を、base `738b74bc88b3791e0084ad22d21d3a24bddc7f26` で引いた出力を置く。

### 型・関数・試験の所在

宣言は次の 3 つのコマンドで引いた。出力は `パス:行:宣言` の形で、先頭の `<base>:` は落とした。

```sh
git grep -nE '^ *(pub )?(fn|struct|enum) (ShaderRuntimeChecks|WgslOptions|__backend_check_wgsl_options)\b' <base> -- crates/core/src/shader_runtime_checks.rs
git grep -nE '^    WgslWithOptions( \{|,)' <base> -- crates/core/src/execution.rs crates/core/src/pipeline_input_kind.rs
git grep -n 'pub mod shader_runtime_checks' <base> -- crates/core/src/lib.rs
```

```text
crates/core/src/shader_runtime_checks.rs:37:pub struct ShaderRuntimeChecks {
crates/core/src/shader_runtime_checks.rs:104:pub struct WgslOptions {
crates/core/src/shader_runtime_checks.rs:130:pub fn __backend_check_wgsl_options(options: &WgslOptions) -> Result<(), ContractError> {
crates/core/src/execution.rs:358:    WgslWithOptions {
crates/core/src/pipeline_input_kind.rs:35:    WgslWithOptions,
crates/core/src/lib.rs:173:pub mod shader_runtime_checks;
```

試験の名前は、`git show <base>:<ファイル>` の出力から `#[test]` の付いた関数の行を抜いた。試験の補助の関数は載せていない。

```text
crates/core/tests/shader_runtime_checks.rs:47:fn the_default_has_both_checks() {
crates/core/tests/shader_runtime_checks.rs:56:fn the_four_values_are_distinct() {
crates/core/tests/shader_runtime_checks.rs:66:fn disabling_loop_bounding_is_the_only_rejected_option() {
crates/core/tests/shader_runtime_checks.rs:78:fn every_backend_table_refuses_the_input_whatever_the_options_are() {
crates/core/tests/shader_runtime_checks.rs:99:fn a_device_that_accepts_the_input_still_refuses_unbounded_loops() {
crates/core/tests/shader_runtime_checks.rs:125:fn render_pipelines_refuse_unbounded_loops_in_either_stage() {
crates/core/tests/shader_runtime_checks.rs:160:fn the_bounds_checks_flag_separates_cache_keys() {
crates/core/tests/shader_runtime_checks.rs:177:fn a_refusal_shows_neither_the_source_nor_the_entry_point() {
```

### 確かめたことと試験の対応

| 確かめたこと | 試験 |
| ------------ | ---- |
| 指定を渡す口 | `the_four_values_are_distinct`・`a_device_that_accepts_the_input_still_refuses_unbounded_loops`（打ち切りありの組を受ける側） |
| 既定の値 | `the_default_has_both_checks` |
| ループの打ち切りなしの拒否 | `disabling_loop_bounding_is_the_only_rejected_option`・`a_device_that_accepts_the_input_still_refuses_unbounded_loops`・`render_pipelines_refuse_unbounded_loops_in_either_stage`・`a_refusal_shows_neither_the_source_nor_the_entry_point` |
| 背後実装の答え | `every_backend_table_refuses_the_input_whatever_the_options_are` |
| キャッシュの鍵 | `the_bounds_checks_flag_separates_cache_keys` |

### 試験の結果

`cargo test -p fandhe-silicon-core --all-features` のうち、次の 4 ファイルの `test result` の行。

| ファイル | 結果 |
| -------- | ---- |
| `crates/core/tests/shader_runtime_checks.rs` | `test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| `crates/core/tests/pipeline_input_kind.rs` | `test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| `crates/core/tests/pipeline_input_gate.rs` | `test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s` |
| `crates/core/tests/pipeline_build_job.rs` | `test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s` |

`cargo test -p fandhe-silicon-core --all-features --doc shader_runtime_checks` の `test result` の行。

```text
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 501 filtered out; finished in 0.01s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 201 filtered out; finished in 0.06s
```

### `#[ignore]` の数

行頭の属性の行だけを数える。コマンドは `git show <base>:<ファイル> | grep -cE '^[[:space:]]*#\[ignore'`。

| ファイル | 数 |
| -------- | -- |
| `crates/core/src/shader_runtime_checks.rs` | 0 |
| `crates/core/tests/shader_runtime_checks.rs` | 0 |
| `crates/core/tests/pipeline_input_kind.rs` | 0 |
| `crates/core/tests/pipeline_input_gate.rs` | 0 |
| `crates/core/tests/pipeline_build_job.rs` | 0 |

### 依存と unsafe の差

1/2 の squash そのものの差で測る。依存の差は `git show --format= <sha> -- Cargo.lock deps-approved.toml Cargo.toml | wc -l`、`crates/core/Cargo.toml` の差は `git show --format= <sha> -- crates/core/Cargo.toml | wc -l`、unsafe の差は `git show --format= -U0 <sha> -- crates` の変更行（`---`・`+++` を除く）のうち `unsafe` を含む行の数、`#[ignore]` の増減は `git show --format= -U0 <sha>` の変更行のうち行頭の `#[ignore` の属性の行の数。

| 段 | squash | 依存の差（行） | `crates/core/Cargo.toml` の差（行） | unsafe の差（行） | `#[ignore]` の増減（行） |
| -- | ------ | -------------- | ------------------------------------ | ----------------- | ------------------------ |
| 1/2 | `738b74bc` | 0 | 15 | 0 | 0 |

`crates/core/Cargo.toml` の 15 行は、`[[test]]` の 1 項目（`shader_runtime_checks`・`required-features = ["test-support"]`）を足した差の出力の行数で、依存の追加ではない。

### CI の run

1/2 のマージ（`738b74bc88b3791e0084ad22d21d3a24bddc7f26`）を祖先に持つ main の push の run は `51227350834`（head は `738b74bc88b3791e0084ad22d21d3a24bddc7f26`）。結論は `success`。

### 契約の crate での名指し

契約の crate に `WgslWithOptions` を名指す行は無い（`git grep -n WgslWithOptions <base> -- crates/contract | wc -l` が 0）。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support,graphics --test shader_runtime_checks
cargo test -p fandhe-silicon-core --doc shader_runtime_checks
cargo test -p fandhe-silicon-core --features test-support --test pipeline_input_gate
```
