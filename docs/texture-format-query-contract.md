# テクスチャの形式の問合せの契約テスト（TASK-1314）の所在と本リポの現状

TASK-1314 の作業を進めるにあたり、記録の所在と本リポの現状の事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
本書の事実はすべて、本リポのコードと下の「確かめ方」のコマンドの出力から書いている。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1314。ポインタのみ）。
内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/core/src/texture_format_query_check.rs` |
| 公開のパス | `fandhe_silicon_core::texture_format_query_check` |
| 公開の条件 | `crates/core/src/lib.rs` で feature `test-support` の裏 |

## 現状の形（1/4）

能力の問合せの口（`Capabilities` の実装。`&dyn Device` を含む）へ鍵の列を流し、戻り値を検査する試験用の関数。鍵の一覧は呼ぶ側が渡す（一覧の所在は `texture_format_key` モジュール）。

違反の型 `TextureFormatQueryViolation`（`#[non_exhaustive]`）

| variant | 持つ値 | 出る場合 |
| ------- | ------ | -------- |
| `Rule` | `CapabilityRuleViolation` | `check_query` が違反を返した |
| `LevelMismatch` | `feature`・`level`・`query` | `query` の段階と `query_ex` の段階が違う |
| `RowlessKeyMismatch` | `feature`・`level`・`query` | 行の無い鍵で、`query_ex` が `UNLISTED_FEATURE_QUERY` でない、または `query` が `Unsupported` でない |

関数

| 名前 | 形 | 返すもの |
| ---- | -- | -------- |
| `check_texture_format_queries` | `(device, keys)` | 全違反（鍵の順。鍵ごとに `Rule` → `LevelMismatch`）。無ければ `Ok(())` |
| `check_rowless_texture_format_keys` | `(device)` | 試しの鍵ごとに最大 1 件の `RowlessKeyMismatch`。無ければ `Ok(())` |
| `texture_format_keys_without_rows` | `(device, keys)` | `query_ex` の理由が `UnknownFeature` の鍵（`keys` の順） |

入力ごとの返し

| 入力 | 返し |
| ---- | ---- |
| 規則に適う行の表 | 3 つの関数が `Ok`・`Ok`・空 |
| 壊れた行（理由なしの `Unsupported` など） | `Rule` を鍵の順に全部集める |
| `query` と `query_ex` の段階が違う | `LevelMismatch` |
| 行の無い値（`UnknownFeature`） | `check_texture_format_queries` では違反にしない |
| 空の `keys` | `Ok(())`・空 |

試しの鍵は 5 件で、いずれも一覧（`TEXTURE_FORMAT_QUERY_KEYS`）に無い鍵。device の panic はそのまま呼び出し元へ伝わる。

対応するテスト（記録時点）: core の中の試験 6 件、doctest 3 件。

確かめ方

```text
cargo test -p fandhe-silicon-core --features test-support --lib texture_format_query_check
cargo test -p fandhe-silicon-core --features test-support --doc texture_format_query_check
```

## 試験用の device の形式の鍵の行（2/4）

試験用の device（`StubDevice`。TASK-156 のポインタ）の `query_ex` を、形式の問合せの鍵の行を持つ表の表引きにした。

| 項目 | 内容 |
| ---- | ---- |
| 表の所在 | `crates/core/src/stub_device.rs` の非公開の `static`（行の型は `capability_table::FeatureRow`、TASK-1114 のポインタ） |
| 鍵 | `texture_format_key::TEXTURE_FORMAT_QUERY_KEYS`（TASK-1313 のポインタ）の並びのまま |

`query_ex` の返し

| 鍵 | 返し |
| -- | ---- |
| 形式の問合せの鍵 | `Unsupported`・理由 `NotSupported`・根拠なし |
| WebGPU の口の 2 鍵 | `WEBGPU_PORT_UNSUPPORTED` |
| それ以外 | `UNLISTED_FEATURE_QUERY` |

`query` は変わらずどの鍵にも `Unsupported` を返し、`limits` も変わらない。

対応するテスト: `stub_device` の中の試験（`texture_format_table_follows_query_key_list`・`texture_format_table_keys_and_queries_pass_shared_checks`・`query_ex_returns_row_value_for_texture_format_keys`・`query_ex_returns_unlisted_value_for_keys_without_rows`・`query_level_matches_query_ex_level`・`webgpu_port_keys_are_not_texture_format_keys`）と、`tests/stub_device_request.rs` の `query_ex_returns_unlisted_value_for_keys_without_rows`。

確かめ方

```text
cargo test -p fandhe-silicon-core --features test-support --lib stub_device
cargo test -p fandhe-silicon-core --features test-support --test stub_device_request
```

## 契約テスト（3/4）

外の crate の統合テスト `crates/core/tests/texture_format_query_contract.rs`（公開のパスだけを使う。feature `test-support` と `fault-injection` が要る）。スレッド・ファイル・環境変数は使わず、設定は `RunSetting::from_lookup` へ渡す。

| 試験 | 入力 | 確かめること |
| ---- | ---- | ------------ |
| `stub_passes_texture_format_query_checks` | 背後実装 4 値 × プロファイル 3 値の試験用の device（`&dyn Device`） | 3 つの関数が `Ok`・`Ok`・空（12 組） |
| `stub_returns_row_values_for_query_keys` | 一覧の 118 鍵 | `query` が `Unsupported`、`query_ex` が `Unsupported`・`NotSupported`・根拠なしで `UNLISTED_FEATURE_QUERY` と違う |
| `astc_row_key_returns_unlisted_value` | `texformat:Astc` | `query_ex` が `UNLISTED_FEATURE_QUERY`、`query` が `Unsupported`。一覧に無い |
| `failed_acquisition_s0_differs_from_stub_unsupported` | `FaultInjecting` + `CapabilityQueryFails` の試験用の device | 118 鍵で `query` と `query_ex` の段階が `S0`、理由・根拠なし、素の device の `query` と違う、`check_texture_format_queries` が `Ok` |
| `checks_accept_key_subsets` | 一覧の先頭 15 件だけ行を持つ表と試験用の device | 部分の列で `Ok`・行の無い鍵が空、全体の一覧では残り 103 件が順に返る |
| `broken_implementations_are_reported` | 壊れた行を 1 件ずつ入れた表と、段階が食い違う実装 | `Rule` の 3 種・`LevelMismatch`・`RowlessKeyMismatch`・行を外した鍵の検出、複数の違反が鍵の順に集まる |
| `panic_in_query_reaches_caller` | 特定の鍵で panic する実装 | panic が呼び出し元へ伝わる |
| `checks_compose_with_test_frame_judge` | 試験の枠の `judge` の本体で 3 つの関数をかける | 試験用の device で `Label::Ok`、壊れた表で `Label::Ng`、未設定で本体を呼ばず `NotRun` |

対応するテスト（記録時点）: 8 本。

確かめ方

```text
cargo test -p fandhe-silicon-core --features test-support,fault-injection --test texture_format_query_contract
```

流れる場所: `make verify`（`--all-features` の clippy・test）と `make wasm-verify`（`crates/core` の試験の wasm32 の型検査）。

## 完了の条件の確かめ（4/4）

4/4（#6720）で、本リポで観測できる事実だけを記録した（ポインタ: `docs/spec/05-tasks.md` の TASK-1314）。GPU の実機なしで実行し、件数は実測。コードと試験は変えていない。

### 確かめ

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 検査の関数の module が feature `test-support` の裏にある | `crates/core/src/lib.rs:65` の `pub mod texture_format_query_check;`（直前に `#[cfg(feature = "test-support")]`）、`cargo check -p fandhe-silicon-core --features test-support` | 終了コード 0 |
| (2) | 一覧の 118 鍵で試験用の device が `CapabilityQuery` を返し、規則と段階の一致の検査に通る | `cargo test -p fandhe-silicon-core --all-features --test texture_format_query_contract` の `stub_passes_texture_format_query_checks`・`stub_returns_row_values_for_query_keys` | 2 件とも ok |
| (3) | 取得失敗の `S0` と `Unsupported` が別の値 | 同上の `failed_acquisition_s0_differs_from_stub_unsupported` | ok |
| (4) | 壊れた値の検出 | `cargo test -p fandhe-silicon-core --features test-support --lib -- texture_format_query_check`、同 `--doc -- texture_format_query_check`、契約テストの `broken_implementations_are_reported` | `--lib` 6 件・`--doc` 3 件 passed、契約テストの 1 件 ok |
| (5) | `texformat:Astc` と一覧に無い鍵が行の無い値 | `astc_row_key_returns_unlisted_value`、(2) の `stub_passes_texture_format_query_checks` の中の `check_rowless_texture_format_keys` | ok |
| (6) | 試験用の device で 118 鍵が行の無い値に落ちない | `stub_passes_texture_format_query_checks` の `texture_format_keys_without_rows`、`cargo test -p fandhe-silicon-core --features test-support --lib -- stub_device` | 空の結果で ok、`--lib` 11 件 passed |
| (7) | 実装を差し替えて流せる | `&dyn Device` を渡す `stub_passes_texture_format_query_checks`、部分の列の `checks_accept_key_subsets`、試験の枠（TASK-23 のポインタ）の `judge` に載せる `checks_compose_with_test_frame_judge` | 3 件とも ok |
| (8) | 試験用の device での契約テストの記録 | `cargo test -p fandhe-silicon-core --all-features --test texture_format_query_contract` | `test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`（base `dc1228d`） |
| (9) | 公開 API の検査 | `make public-api-check`（TASK-10 のポインタ）・`make public-api-sdk-check`（TASK-13 のポインタ）・`make public-name-check`・`make public-api-webgpu-check`・`make core-deps-check` | すべて終了コード 0。core の行は `wgpu_type_refs=0 wgpu_other_refs=0`・`sdk_type_refs=0 sdk_other_refs=0`・`name_hits=0`（production・all-features とも）。集計は `webgpu_names_total=0`・`unexpected=0 missing=0` |
| (10) | CI で流れる場所 | 上の 3/4 の節の表。`gh run list --branch main --workflow ci.yml` | 1/4 のマージ `db4c842` は run 41370940336 success、2/4 の `ac8cb31` は run 41372460298 success、3/4 の `dc1228d` は run 41374030020 success |
| (11) | 依存 0・unsafe の追加 0 | `7bbc838` から `dc1228d` までの `Cargo.lock`・`deps-approved.toml`・`crates/core/Cargo.toml` の差分、`grep -c '^\[\[approval\]\]' deps-approved.toml`、`grep -n forbid crates/core/src/lib.rs`、`grep -c unsafe crates/core/src/texture_format_query_check.rs`、`cargo tree -p fandhe-silicon-core -e normal --depth 1` | `Cargo.lock`・`deps-approved.toml` は差分なし、`crates/core/Cargo.toml` は `[[test]] texture_format_query_contract`（`required-features = ["test-support", "fault-injection"]`）の 4 行の追加、承認の記録 4 件のまま、`:35` に `#![forbid(unsafe_code)]`、`unsafe` は 0 件、core の外部依存は 0 件 |
| (12) | 品質ゲート | `make check`・`make verify`・`make deny`・`make deps-check`・`make build-profiles`・`make wasm-verify` | すべて終了コード 0 |

上の表の `lib.rs:65` は記録時点の値で、今は `lib.rs:72` が `pub mod texture_format_query_check;` である。
その後 `lib.rs` に行が入り、今は `lib.rs:74` が `pub mod texture_format_query_check;` である。

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-1314）。確かめた base は `dc1228d54be1b56045e9ac93848f13cb5a31b8ee`。

### 再実行の契機

- `crates/core/src/texture_format_query_check.rs`・`crates/core/src/stub_device.rs`・`crates/core/tests/texture_format_query_contract.rs`・`crates/core/tests/stub_device_request.rs` を変えたとき。
- `TEXTURE_FORMAT_QUERY_KEYS` の鍵が変わったとき。
- 公開 API の検査（`scripts/public-api-check.sh` ほか）を変えたとき。

## 作成の結果との一致の検査（TASK-1948）

`texture_format_query_check` モジュール（feature `test-support`）の `check_texture_format_creation` は、形式ごとに、標本化の用途の要素の段階とテクスチャの作成の結果を照らす。

引数は `(caps, textures, rows)` で、`caps` は `Capabilities` の実装、`textures` は `&dyn TextureOps`、`rows` は `TextureFormatRow` の列。

| 項目 | 内容 |
| ---- | ---- |
| 段階 | `caps.texture_format_features(format)` の `UsageTextureBinding` の要素の段階。`S2` を満たすかを `satisfies` で判定する |
| 作成 | 形式ごとに `create_texture` を 1 回呼ぶ。2 次元・幅と高さはブロックの 4 倍・層 1・用途 `TEXTURE_BINDING` |
| 後始末 | 作れた handle は `destroy_texture` へ渡す |
| 戻り値 | 違反を `rows` の順・鍵の順に全部集める。無ければ `Ok(())`（空の `rows` も同じ） |

違反の型 `TextureFormatCreateViolation`（`#[non_exhaustive]`）

| variant | 持つ値 | 出る場合 |
| ------- | ------ | -------- |
| `Created` | `format`・`level` | 段階が `S2` を満たさず、作成が成功した |
| `ErrorMismatch` | `format`・`level`・`error` | 段階が `S2` を満たさず、エラーが下の形でない |
| `Refused` | `format`・`level`・`error` | 段階が `S2` を満たし、作成が失敗した |

段階が `S2` を満たさない形式で通すエラーは、`required` が `S2` の `CapabilityInsufficient` で、次のどちらかのもの。

- `feature` が形式の鍵で、`actual` が要素の段階
- `feature` が形式の要る機能（`required_feature`）で、`actual` がその `query` の段階。その段階は `S2` を満たさない

対応するテスト（`crates/core/tests/texture_format_creation_check.rs`。試験用の device はファイルの中に置く）: 11 本。

- `agreeing_device_passes_for_every_level`
- `missing_required_feature_is_accepted`
- `wrong_required_feature_refusal_is_reported`
- `created_despite_unsupported_is_reported`
- `unsupported_operation_error_is_reported`
- `wrong_fields_are_reported`
- `refused_usable_format_is_reported`
- `required_feature_disagreeing_with_element_is_reported`
- `violations_keep_row_order_and_empty_rows_pass`
- `descriptor_uses_sampling_usage_and_block_multiple`
- `check_composes_with_test_frame_judge`

確かめ方

```text
cargo test -p fandhe-silicon-core --features test-support --lib texture_format_query_check
cargo test -p fandhe-silicon-core --features test-support --doc texture_format_query_check
cargo test -p fandhe-silicon-core --features test-support --test texture_format_creation_check
```

## 完了の条件の確かめ（TASK-1948 の 2/2）

上の節の検査と試験を、base `1e60336d` で確かめた。この base は 1/2（#17032）の PR #22737 の squash `da5bb7bc089467e0986a9f5e1c663c92f1b7d474` を祖先に持つ。コードと試験は変えていない。

### 確かめ

| 確かめること | 当たる試験 | 結果 |
| ------------ | ---------- | ---- |
| 段階が `S2` を満たさない形式の作成の失敗を、試験の枠の `judge` の本体で確かめる。要素が `Unsupported` のとき、値の合う device は `Label::Ok`、作成がいつも `ContractError::Unsupported` を返す device は `Label::Ng`、設定が無ければ本体を呼ばず `NotRun` | `check_composes_with_test_frame_judge` | ok |
| 要素の段階 8 値のそれぞれで、`S2` を満たせば作成が成功し、満たさなければ失敗して、違反が無い | `agreeing_device_passes_for_every_level` | ok |
| 段階と作成の結果の食い違いを、形式を添えた違反として返す | `created_despite_unsupported_is_reported`・`unsupported_operation_error_is_reported`・`wrong_fields_are_reported`・`wrong_required_feature_refusal_is_reported`・`refused_usable_format_is_reported`・`required_feature_disagreeing_with_element_is_reported` | ok |
| device を差し替えられる | 引数は `Capabilities` の実装と `&dyn TextureOps`。試験はファイルの中の device の値と返しを差し替えて流す | ok |

足した試験は 11 本で、名前は上の節の一覧のとおり。

| コマンド | 結果 |
| -------- | ---- |
| `cargo test -p fandhe-silicon-core --features test-support --lib texture_format_query_check` | `8 passed; 0 failed; 0 ignored` |
| `cargo test -p fandhe-silicon-core --features test-support --doc texture_format_query_check` | `5 passed; 0 failed; 0 ignored`（続くもう 1 組の結果の行は `0 passed; 0 failed`） |
| `cargo test -p fandhe-silicon-core --features test-support --test texture_format_creation_check` | `11 passed; 0 failed; 0 ignored` |

### 1/2 の差の増減

| 項目 | 測ったコマンド | 結果 |
| ---- | -------------- | ---- |
| unsafe | `git show --format= -U0 da5bb7bc -- crates` の足し引きの行のうち `unsafe` を含む行の数 | 0 |
| 依存 | `git show --format= da5bb7bc -- Cargo.lock deps-approved.toml Cargo.toml`、同 `-- crates/core/Cargo.toml` | 前者は差分なし。後者は `[[test]] texture_format_creation_check`（`required-features = ["test-support"]`）の 1 組だけ |
| `#[ignore]` | 同じ足し引きの行のうち、行頭が `#[ignore` の属性の行の数 | 0 |

### CI

| 項目 | 値 |
| ---- | -- |
| run | `ci.yml` の main の push の run 50969307301 |
| headSha | `1e60336d24e5532b2a03ce48f8ab7245415c9e30`（`da5bb7bc` を祖先に持つ） |
| 結論 | `success` |
| 確かめたコマンド | `gh run view 50969307301 --json status,conclusion,headSha`、`git merge-base --is-ancestor da5bb7bc 1e60336d` |

## 段の表

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/4 | #6717 | 形式の問合せの鍵を流す検査の関数 |
| 2/4 | #6718 | 試験用の device の形式の鍵の行 |
| 3/4 | #6719 | 契約テストと陽性対照 |
| 4/4 | #6720 | 確かめ |

関連: 形式ごとの能力の値の形式の単位の一致の検査は [texture-format-features.md](texture-format-features.md)。

## 今の値の補い（base 70ab958）

記録時点の表と既存の節は書き換えない。以下は base `70ab958` で観測した今の値（実行環境は GPU なしの Linux）。

訂正: 「`query_ex` の返し」の表の後の「`query` は変わらずどの鍵にも `Unsupported` を返し」は、今は `API_DEVICE_CREATE_TEXTURE`・`API_DEVICE_CREATE_SAMPLER` の 2 鍵に当たらない。試験用の device は `query_ex` でこの 2 鍵に `CapabilityLevel::S2`・理由なし・根拠なしを返し、`query` は `query_ex` の段階（`CapabilityLevel::S2`）を返す。形式の問合せの鍵と WebGPU の口の 2 鍵の返しは表のとおりで、`limits` は変わらない。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「`query_ex` の返し」の表の後の文 | `query` はどの鍵にも `Unsupported` → 上の 2 鍵だけ `CapabilityLevel::S2`、ほかの鍵は表のとおり `Unsupported` | `grep -n 'CREATE_OPERATION_QUERY' crates/core/src/stub_device.rs`、`cargo test -p fandhe-silicon-core --features test-support --test stub_device_create_keys` |

## 今の値の補い（base b410c450）

記録時点の表と既存の節は書き換えない。以下は base `b410c450` に対する、`BackendKind::Gl` を試験の並びに足した後の今の値。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「契約テスト（3/4）」の `stub_passes_texture_format_query_checks` | 背後実装 4 値 × プロファイル 3 値の 12 組 → 背後実装 5 値 × プロファイル 3 値の 15 組 | `cargo test -p fandhe-silicon-core --features test-support,fault-injection --test texture_format_query_contract` |
