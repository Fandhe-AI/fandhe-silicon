# 全 feature の型検査と動的ロードの宣言の確かめ（TASK-230）

本リポのコードと公開テストから観測できる事実だけを記録する。
private spec 側の記録に従う（ポインタのみ）。

## 手順と宣言の固定（1/2）（TASK-230）

契約の crate は Vulkan のローダと CUDA のドライバを実行時に読み込む宣言で依存しており、ローダ・CUDA toolkit が無い環境でもリンクまで通る。その宣言を device の要らない試験で固定し、型検査・ビルド・試験を流す手順と CI の対応を記す。

### 所在

| 物 | 場所 | 確かめ方 |
| -- | ---- | -------- |
| `ash`・`cudarc` の宣言 | `crates/contract/Cargo.toml`（`ash` は `loaded`・`std`、`cudarc` は `driver`・`nvrtc`・`fallback-dynamic-loading`・`cuda-12060`。どちらも `default-features = false`） | `grep -n -E '^(ash\|cudarc) = ' crates/contract/Cargo.toml` |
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
| `the_manifest_declares_the_dynamic_loading_features` | 実物の本文 → 問題なし。`ash` の行に `"linked"` が無い |
| `a_static_linking_feature_is_reported` | `ash` の feature に `"linked"` を足した入力 → 問題あり |
| `a_changed_cudarc_feature_set_is_reported` | `cudarc` の feature を 1 つ外した入力・1 つ足した入力 → どちらも問題あり |
| `default_features_left_on_is_reported` | `ash`・`cudarc` それぞれの `default-features = false` を外した入力 → どちらも問題あり |
| `unreadable_shapes_are_reported` | 行が 0 本・2 本・feature の配列が閉じない入力 → どれも問題あり |
| `a_commented_default_off_does_not_count` | `default-features = false` を外して行末のコメントに置いた入力 → どちらも問題あり |
| `a_feature_added_through_the_features_table_is_reported` | `[features]` に `ash/linked`・`ash?/linked`・`cudarc/static-linking`・`cudarc?/static-linking` を足した入力 → どれも問題あり |
| `single_quoted_feature_specs_are_read_too` | 単一引用符で `ash/linked` を足した `[features]` の項目・単一引用符の feature の配列 → どちらも問題あり |
| `a_spaced_features_table_header_is_read_too` | 見出しを `[ features ]` にして `ash/linked` を足した入力 → 問題あり |
| `a_quoted_features_table_header_is_read_too` | 見出しを `["features"]`・`['features']`・`[ "features" ]` にして `ash/linked` を足した入力 → どれも問題あり |
| `a_multiline_array_does_not_end_the_features_table` | `[features]` の中の複数行の配列の後に `ash/linked` を足した入力 → 問題あり |
| `escaped_strings_are_rejected_as_unsupported` | `[features]` の項目または `ash` の feature の配列に `\u` のエスケープを使った入力 → 未対応の形として問題あり |

feature の集合は順序によらない完全一致で比べる。

### 確かめ方と手元の結果

- `cargo test -p fandhe-silicon-contract --test loader_features`: 12 件通過、0 件失敗
- 手順の表の 5 コマンド: いずれも終了コード 0。`cargo test` の通過は `backend-vulkan,backend-cuda` が 603 件、`backend-vulkan` が 347 件、`backend-cuda` が 411 件（失敗 0 件）

確かめた base は `51e1834`。
