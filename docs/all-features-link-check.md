# 全 feature の型検査と動的ロードの宣言の確かめ（TASK-230）

本リポのコードと公開テストから観測できる事実だけを記録する。
private spec 側の記録に従う（ポインタのみ）。

## 手順と宣言の固定（1/2）（TASK-230）

契約の crate は Vulkan のローダと CUDA のドライバを実行時に読み込む宣言で依存しており、ローダ・CUDA toolkit が無い環境でもリンクまで通る。その宣言を device の要らない試験で固定し、型検査・ビルド・試験を流す手順と CI の対応を記す。

### 所在

| 物 | 場所 | 確かめ方 |
| -- | ---- | -------- |
| `ash`・`cudarc` の宣言 | `crates/contract/Cargo.toml`（`ash` は `loaded`・`std`、`cudarc` は `driver`・`nvrtc`・`cublas`・`fallback-dynamic-loading`・`cuda-12060`。どちらも `default-features = false`） | `grep -n -E '^(ash\|cudarc) = ' crates/contract/Cargo.toml` |
| 宣言を固定する試験 | `crates/contract/tests/loader_features.rs` | `cargo test -p fandhe-silicon-contract --test loader_features` |
| CI が呼ぶ検査の実体 | `scripts/verify.sh`・`scripts/build-profiles.sh` | 下の「CI の対応」 |

`ash` を静的リンクの feature（`linked`）にするとローダの無い環境でリンクに失敗するため、`loaded` で実行時に読み込む。

### 手順

ローダ・CUDA toolkit の無い環境で流す。

| コマンド | 見る点 |
| -------- | ------ |
| `cargo check --workspace --all-features --locked` | エラー 0 件で `Finished` の行が出る（警告は出てよい） |
| `cargo check -p fandhe-silicon-contract --no-default-features --features backend-vulkan,backend-cuda` | 同上 |
| `cargo test -p fandhe-silicon-contract --no-default-features --features backend-vulkan,backend-cuda` | リンクまで通り、device の要らない試験が通る |
| `cargo test -p fandhe-silicon-contract --no-default-features --features backend-vulkan` | 同上（背後実装ごと） |
| `cargo test -p fandhe-silicon-contract --no-default-features --features backend-cuda` | 同上（背後実装ごと） |

### CI の対応

| 検査 | 内容 | 確かめ方 |
| ---- | ---- | -------- |
| `scripts/verify.sh` | workspace の `--all-features` の clippy と test。CI の `verify`（Linux）と `verify-macos` が `make verify` で呼ぶ | `git grep -n -e '--all-features' -- scripts/verify.sh`、`git grep -n 'make verify' -- .github/workflows/ci.yml` |
| `scripts/build-profiles.sh` | 契約の crate の `--all-features` の build・clippy・test と、`NATIVE_SETS` の組ごとの build・clippy・test。`backend-vulkan` 単独・`backend-cuda` 単独の行と、両方の背後実装を含む組の行がある（`backend-vulkan,backend-cuda` ちょうどの行は無い）。CI の `verify` と `verify-macos` が `make build-profiles` で呼ぶ | `git grep -n -e 'backend-vulkan' -e 'backend-cuda' -- scripts/build-profiles.sh`、`git grep -n 'make build-profiles' -- .github/workflows/ci.yml` |

CI は `cargo check --locked` そのものは流さない。clippy・test の `--all-features` が型検査を兼ねる。

### 試験

| 試験 | 入力 → 期待 |
| ---- | ----------- |
| `the_manifest_declares_the_dynamic_loading_features` | `cargo metadata --no-deps` の実物の JSON → 問題なし |
| `a_static_linking_feature_is_reported` | `ash` の feature に `linked` を足した入力 → 問題あり |
| `a_changed_cudarc_feature_set_is_reported` | `cudarc` の feature を 1 つ外した入力・1 つ足した入力 → どちらも問題あり |
| `default_features_left_on_is_reported` | `ash`・`cudarc` それぞれの `uses_default_features` を真にした入力 → どちらも問題あり |
| `unreadable_shapes_are_reported` | 依存が 0 本・2 本・feature の列が読めない・package が無い入力 → どれも問題あり |
| `a_feature_added_through_the_features_table_is_reported` | `[features]` に `ash/linked`・`ash?/linked`・`cudarc/static-linking`・`cudarc?/static-linking` を足した入力 → どれも問題あり |
| `a_feature_added_through_a_renamed_dependency_is_reported` | `ash` に別名（`vk`・`ash_alias`）を付け、`[features]` に `<別名>/linked` を足した入力 → どちらも問題あり |
| `escaped_or_quoted_toml_forms_reach_the_same_check` | 見出しを `["features"]`・`['features']`・`[ features ]` にした一時 manifest と、`\u002f` のエスケープで `ash/linked` を書いた一時 manifest → どれも問題あり |

manifest は cargo が解釈した JSON を読むので、TOML の書き方の違いによる迂回は無い。feature の集合は順序によらない完全一致で比べる。

### 確かめ方と手元の結果

- `cargo test -p fandhe-silicon-contract --test loader_features`: 8 件通過、0 件失敗
- 手順の表の 5 コマンド: いずれも終了コード 0。`cargo test` の通過は `backend-vulkan,backend-cuda` が 604 件、`backend-vulkan` が 348 件、`backend-cuda` が 412 件（失敗 0 件）

確かめた base は `51e1834`。

## 完了の条件の確かめ（2/2）（TASK-230）

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-230 を指す。

時点のコミット: `cadead4f`（1/2 の squash、#21976）。`docs/spec` の gitlink は `c4ee3ed8`。
(2)(3) は作業木（`origin/main` の `af5ecaf1`）で流した結果で、時点のコミットとは別。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の宣言 | `git grep -n 'fn <名前>' cadead4f -- crates/contract/tests/loader_features.rs` | 下の表の 8 本 |
| 2 | 試験の実行 | `cargo test -p fandhe-silicon-contract --test loader_features` | `test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out` |
| 3 | 全 feature の型検査 | `cargo check --workspace --all-features --locked` | 終了コード 0。末尾の行は `Finished` で始まる `dev` profile の行 |
| 4 | 依存 0・unsafe 0 | `git diff --stat cadead4f^ cadead4f -- Cargo.lock deps-approved.toml`、`git diff -U0 cadead4f^ cadead4f -- crates` の `unsafe` を含む行の数、`make deps-check` | 1 つ目は出力なし、2 つ目は 0、`make deps-check` は終了コード 0 |
| 5 | main の push の CI | `gh run view 48419438692 --json conclusion,event,headBranch,headSha`（run の番号 4561）、`git log --format=%h 32b215ee` に `cadead4f` が含まれるか | event `push`・branch `main`・conclusion `success`、headSha `32b215ee81a6842e00b2694d43ba412a856f3edd`。`cadead4f` はその祖先 |
| 6 | CI のログの試験の行 | `gh run view --job 148720589466 --log`（`make verify (fmt + clippy + test)`）と `gh run view --job 148720930988 --log`（`make verify + build-profiles (macos-latest)`）を (1) の 8 本の名前で grep | どちらも `test <名前> ... ok` の行が 208 行（8 本 × 26 回）。`FAILED` は 0 行。例: `test the_manifest_declares_the_dynamic_loading_features ... ok` |

(1) の表。行は `cadead4f` の時点。

| 試験の名前 | 行 |
| ---------- | -- |
| `the_manifest_declares_the_dynamic_loading_features` | 390 |
| `a_static_linking_feature_is_reported` | 396 |
| `a_changed_cudarc_feature_set_is_reported` | 404 |
| `default_features_left_on_is_reported` | 430 |
| `unreadable_shapes_are_reported` | 440 |
| `a_feature_added_through_the_features_table_is_reported` | 463 |
| `a_feature_added_through_a_renamed_dependency_is_reported` | 475 |
| `escaped_or_quoted_toml_forms_reach_the_same_check` | 492 |

(4) の `cadead4f^` は、1/2 の 1 つ前のコミット。
(6) の macOS の job は `.github/workflows/ci.yml` の `if: ${{ !cancelled() && github.event_name != 'pull_request' }}` により、PR では走らず push で走る。
