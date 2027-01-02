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
| MSL のコンパイルと入口名の探し・関数の種類の照らし | `compile_function`・`compile_function_of`・`check_kernel_function` | `git grep -n "fn compile_function\|fn check_kernel_function" -- crates/contract/src` |
| パイプライン状態の作成 | `create_pipeline`・`create_pipeline_with_requirements`・`reflect_function` | `git grep -n "fn create_pipeline\|fn reflect_function" -- crates/contract/src/backend_metal.rs` |

## 返る値

`compute()` の 4 つの作成の入口（`create_pipeline`・`create_pipeline_checked`・`create_pipeline_with_requirements`・`create_pipeline_checked_with_requirements`）は、同じ入力に同じ値を返す。

| 入力 | `kind` | `reason` |
| ---- | ------ | -------- |
| 文法の誤った MSL | `msl` | `MSL compilation failed: <Metal の説明文>` |
| 正しい MSL と、無い入口名 | `msl` | ``entry point `<名前>` was not found in the MSL source`` |
| 正しい MSL と、compute の関数でない入口（頂点・フラグメントなど） | `msl` | ``entry point `<名前>` is not a kernel function`` |

関数の種類は、関数を取り出した直後に照らす。必須の function constant の照らし・特殊化・パイプライン状態の作成より前で、binary archive の 3 つの口（feature `artifact-inspection`）と差し替えの 2 つの口（feature `hot-reload`）も同じ所を通る。

パイプライン状態の作成が失敗したときは、`kind` が `compute-pipeline`、`reason` が `pipeline state creation failed: <説明文>` の形で返る。

## 診断の文言の渡り方

Metal の説明文（`NSError` の `localizedDescription`）は `reason` の文字列に載る。診断の一覧は、パイプラインを作らない `ComputeOps::compile_diagnostics` が返す（[compile-diagnostics](compile-diagnostics.md)）。

## 試験

結果の名前の部品 `outcome_name` は、次の 4 通りに写す。

| 結果 | 名前 |
| ---- | ---- |
| `Ok` | `ok` |
| `ArtifactRejected` の `kind` が `msl` | `msl` |
| `ArtifactRejected` の `kind` が `compute-pipeline` | `compute-pipeline` |
| それ以外 | `other` |

- device の要らない試験 `outcome_name_maps_each_result_shape` が、4 通りと `render-pipeline`・`InvalidArgument` を照らす。
- device の要らない試験 `only_the_compute_pipeline_kind_is_a_pipeline_state_rejection` は、判定の部品 `is_pipeline_state_rejection` が `compute-pipeline` の拒否だけを通し、`Ok`・`msl`・`render-pipeline`・`InvalidArgument` を通さないことを照らす。
- device の要る試験 `a_broken_msl_and_a_missing_entry_are_rejected_with_the_msl_kind_by_every_compute_entry` は、4 つの入口 × 2 つの入力で上の表の値を照らす。壊れた MSL は `reason` の頭と空でない説明文を、無い入口名は `reason` の全文を照らす。最後に同じ device で正しい kernel が受け付けられ、その番号が拒否を起こさなかった別の device の最初の番号と等しい（拒否が番号を消費しない）ことを照らす。
- device の要る試験 `a_function_of_another_kind_is_rejected_with_the_msl_kind_by_every_compute_entry` は、頂点・必須の定数を宣言する頂点・フラグメントの 3 つの入口を、4 つの作成の入口 × 4 つの MSL の入力に渡し、`reason` の全文と、番号を消費しないことを照らす。
- `crates/contract/src/backend_metal.rs` の `device_tests::function_kind` の 2 本（device が要る）は、差し替えの 2 つの口が断って中身を変えないことと、binary archive の 3 つの口がファイルに触る前に断ることを照らす。device の要らない `the_kernel_check_comes_before_the_constants_and_only_rendering_skips_it` は、値と、照らす所の順の字句を照らす。

## パイプライン状態の作成が失敗しうる入力の候補（2/3）

MSL のコンパイルは通り、パイプライン状態の作成だけが失敗する入力を、1 候補 1 本の device の要る試験で `create_pipeline` に渡す。

| 候補名 | 試験名 | 入力の MSL の要点 | 入口名 |
| ------ | ------ | ----------------- | ------ |
| `threadgroup_memory_over_the_limit` | `candidate_threadgroup_memory_over_the_limit` | `threadgroup float big[16384];`（64 KiB）を持つ kernel | `k` |
| `max_total_threads_over_the_limit` | `candidate_max_total_threads_over_the_limit` | `[[max_total_threads_per_threadgroup(4096)]]` を付けた kernel | `k` |

### 出力の行の形

各試験は結果を `outcome_name` で名前にし、標準出力に次の 1 行だけを書く。

```text
candidate=<候補名> outcome=<名前>
```

`<名前>` は `ok`・`msl`・`compute-pipeline`・`other` のどれか。試験は名前が `compute-pipeline` のときだけ通り、`ok`・`msl`・`other` なら失敗する。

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

## 完了の条件の確かめ（TASK-489）

記録の正は private spec 側にある（ポインタのみ）。対象は TASK-489。
時点のコミットは `ef127d73`。1/3 の squash は `8dfdbf43`、2/3 の squash は `ec1a7ba4`。
device の要る 4 本は流していない（`--ignored` を付けない）。コードを引く `git grep`・`git show` と手元のコマンドは時点のコミットに当てた。macOS だけでコンパイルされる試験の一覧と `test result:` は CI のログから取った。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | 試験のファイルの行頭の `#[test]`・`#[ignore` を数え、5 本の関数を引く | `#[test]` は 5、`#[ignore` は 4。device の要る 4 本の直前に `#[ignore = "touches the Metal device; run only in a dedicated device session"]`。先頭に `#![cfg(target_os = "macos")]` |
| (2) | 試験の一覧と `test result:` | macOS の job の `make verify` のログ | 5 本が並び、部品の試験は `ok`、device の要る 4 本は `ignored`。`test result: ok. 1 passed; 0 failed; 4 ignored; 0 measured; 0 filtered out` |
| (3) | 拒否の箇所 | `backend_metal.rs` を `git grep` で引く | `compile_function` が `msl` の `kind` で拒否し、`create_pipeline` 系が `compute-pipeline` の `kind` で拒否する |
| (4) | unsafe | 1/3・2/3 の各 squash の `crates` の差に含まれる `unsafe` の行を数える。時点のコミットで個数の試験を流す | 2 点とも 0。個数の試験は `ok` |
| (5) | 依存 | 1/3・2/3 の各 squash の差 | 1/3 は `crates/contract/Cargo.toml` だけで、差は `[[test]]` の 1 節。2/3 は空。時点のコミットで `make deps-check` は ok |
| (6) | CI | 2/3 の squash を祖先に持つ main の push の `ci.yml` の run | 1/3 の squash は 2/3 の squash の祖先（`exit=0`）。2/3 の squash は run の headSha の祖先（`exit=0`）。run は 48050744296、`conclusion` は `success`、headSha は `6dd3161ff28fb30183f734d81f7d4dfa7d93ef1a` |

- (1) 試験の宣言（`ef127d73` のファイルの行番号）:

    ```text
    7:#![cfg(target_os = "macos")]
    109:#[test]
    110:fn outcome_name_maps_each_result_shape() {
    131:#[test]
    132:#[ignore = "touches the Metal device; run only in a dedicated device session"]
    133:fn a_broken_msl_and_a_missing_entry_are_rejected_with_the_msl_kind_by_every_compute_entry() {
    244:#[test]
    245:#[ignore = "touches the Metal device; run only in a dedicated device session"]
    246:fn candidate_threadgroup_memory_over_the_limit() {
    257:#[test]
    258:#[ignore = "touches the Metal device; run only in a dedicated device session"]
    259:fn candidate_max_total_threads_over_the_limit() {
    270:#[test]
    271:#[ignore = "touches the Metal device; run only in a dedicated device session"]
    272:fn candidate_vertex_function_as_compute_entry() {
    ```

- (2) CI のログ（run 48050744296 の macOS の job の `make verify` の段。時刻の列を除いた）:

    ```text
    running 5 tests
    test a_broken_msl_and_a_missing_entry_are_rejected_with_the_msl_kind_by_every_compute_entry ... ignored, touches the Metal device; run only in a dedicated device session
    test candidate_max_total_threads_over_the_limit ... ignored, touches the Metal device; run only in a dedicated device session
    test candidate_threadgroup_memory_over_the_limit ... ignored, touches the Metal device; run only in a dedicated device session
    test candidate_vertex_function_as_compute_entry ... ignored, touches the Metal device; run only in a dedicated device session
    test outcome_name_maps_each_result_shape ... ok

    test result: ok. 1 passed; 0 failed; 4 ignored; 0 measured; 0 filtered out; finished in 0.00s
    ```

- (3) 拒否の箇所（`ef127d73` の `crates/contract/src/backend_metal.rs` を `git grep -n` で引いた行。`compute-pipeline` の行は先頭の 2 か所だけ載せる）:

    ```text
    13376:        fn compile_function(
    13396:                .map_err(|e| rejected("msl", "MSL compilation failed", &e))?;
    13403:                    reason: format!("entry point `{entry_point}` was not found in the MSL source"),
    13491:                    kind: "compute-pipeline",
    13492:                    reason: format!("pipeline state creation failed: {}", describe(&e)),
    13532:                    kind: "compute-pipeline",
    13533:                    reason: format!("pipeline state creation failed: {}", describe(&e)),
    ```

- (4) unsafe（各 squash の `crates` の差の `unsafe` の行数。続けて個数の試験）:

    ```text
    8dfdbf43: 0
    ec1a7ba4: 0
    $ cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count
    running 1 test
    test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s
    ```

- (5) 依存（各 squash の `Cargo.lock`・`deps-approved.toml`・`Cargo.toml`・`crates/*/Cargo.toml` の差のファイル名。`crates/contract/Cargo.toml` の差は 1/3 の `[[test]]` の 1 節）:

    ```text
    8dfdbf43: crates/contract/Cargo.toml
    ec1a7ba4: （空）
    +[[test]]
    +name = "backend_metal_artifact_failure_check"
    +required-features = ["backend-metal"]
    $ make deps-check
    [deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
    ```

- (6) CI（祖先の確かめの終了コードと run の記録）:

    ```text
    8dfdbf43 は ec1a7ba4 の祖先: exit=0
    ec1a7ba4 は 6dd3161f の祖先: exit=0
    event=push  headBranch=main  conclusion=success  headSha=6dd3161ff28fb30183f734d81f7d4dfa7d93ef1a
    ```
