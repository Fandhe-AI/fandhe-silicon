# Metal の背後実装の Vulkan 専用の 4 機能の問合せの値（TASK-1226）の所在と本リポの現状

TASK-1226 の作業のうち、Metal の背後実装の `Capabilities::query`・`query_ex` が Vulkan 専用の 4 機能に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。能力の表と問合せは [metal-capability-query](metal-capability-query.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1226。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 表の行 | `crates/contract/src/backend_metal.rs` の `METAL_FEATURE_TABLE` の 4 行。規則は `MetalRule::NoApi`、`source` は `Metal API reference` | `grep -n 'rule: MetalRule::NoApi' crates/contract/src/backend_metal.rs` |
| 規則の当て方 | 同じファイルの `metal_evaluate`（`metal_capability_of` から呼ばれる）。`MetalRule::NoApi` は欄を持たず、根拠は行ごとに変わらない | `grep -n 'MetalRule::NoApi =>' crates/contract/src/backend_metal.rs` |
| device に触らない試験 | `backend_metal.rs` の `vulkan_only_feature_tests` module の 3 本（どの OS でも流れる） | 下の「device に触らない試験」 |
| device の要る試験 | `backend_metal.rs` の `imp` module の `vulkan_only_feature_device_tests` の 4 本（macOS でだけビルドされる） | 下の「device の要る試験（3/4）」 |

## Vulkan 専用の 4 機能の行（2/4）

`metal_capability_of`（`MetalDevice` の `query`・`query_ex` が呼ぶ）は、次の 4 つの鍵に、device を作る時点で捕捉した Apple の GPU family を読まずに答える。捕捉の失敗でも値は変わらない。

| 鍵 | level | 理由 | 根拠 |
| -- | ----- | ---- | ---- |
| `FEATURE_VULKAN_EXTERNAL_MEMORY_FD` | `Unsupported` | `NoApi` | なし |
| `FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32` | `Unsupported` | `NoApi` | なし |
| `FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF` | `Unsupported` | `NoApi` | なし |
| `FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING` | `Unsupported` | `NoApi` | なし |

`FEATURE_VULKAN_EXTERNAL_MEMORY_FD` は前から表に行があり、根拠が `RuntimeApi` → なしに変わった。ほかの 3 つの鍵は表に行が無く、理由が `UnknownFeature` → `NoApi` に変わった（段階と根拠は同じ）。
ほかの鍵の値は変わらない。

### device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `vulkan_only_feature_tests::the_no_api_rows_are_the_four_keys` | 規則が `MetalRule::NoApi` の行の鍵の並びが上の 4 つと、ポリゴンの点の塗り・保守的ラスタライズの 2 つ（[metal-raster-feature-query](metal-raster-feature-query.md)）で、鍵ごとに表の行が 1 つ |
| `vulkan_only_feature_tests::the_four_keys_are_no_api_without_evidence_for_every_capture` | 上の 6 つの鍵 × 捕捉の失敗・Apple の family なし・世代 1〜9 で、`metal_capability_of` が `Unsupported`・`NoApi`・根拠なし |
| `vulkan_only_feature_tests::only_the_four_keys_are_no_api_for_every_capture` | 4 つの鍵の一覧（機能・downlevel・上限・テクスチャの形式）× 同じ捕捉で、理由が `NoApi` の鍵が上の 6 つだけ |

既存の `capability_tests::no_api_row_returns_no_api` と `family_answer_tests::a_no_above_the_ceiling_gives_the_table_value_and_not_s0` も、`FEATURE_VULKAN_EXTERNAL_MEMORY_FD` の根拠なしを照らす。

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::vulkan_only_feature_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::vulkan_only_feature_tests
cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::vulkan_only_feature_tests
```

3 本とも `3 passed; 0 failed; 0 ignored` になる。共通の規則の検査（`check_query`）は、`--all-features` の `capability_tests::table_passes_the_common_checks` が鍵の一覧の全部に当てる。

## device の要る試験（3/4）

どれも `#[ignore = "touches the Metal device; run only in a dedicated device session"]` が付き、既定では流れない。
`MetalDeviceProvider::request`（`ComputeOnly`。feature `graphics` のビルドでは `Graphics` も）で開いた device で、`query_ex` が `Unsupported`・`NoApi`・根拠なし、`query` が `Unsupported` であることを照らし、プロファイルごとに `query: profile=<プロファイル> feature=<鍵> level=<段階> reason=<理由> evidence=<根拠>` の 1 行を標準出力に出す。

| 試験 | 鍵 |
| ---- | -- |
| `vulkan_only_feature_device_tests::external_memory_fd_is_no_api_over_the_device` | `FEATURE_VULKAN_EXTERNAL_MEMORY_FD` |
| `vulkan_only_feature_device_tests::external_memory_win32_is_no_api_over_the_device` | `FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32` |
| `vulkan_only_feature_device_tests::external_memory_dma_buf_is_no_api_over_the_device` | `FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF` |
| `vulkan_only_feature_device_tests::google_display_timing_is_no_api_over_the_device` | `FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING` |

既存の device の要る試験のうち、`FEATURE_VULKAN_EXTERNAL_MEMORY_FD` の期待の根拠を `RuntimeApi` → なしに直したのは次の 3 本。試験の名前と本数は変わらない。

| 試験 | 置き場 |
| ---- | ------ |
| `selected_features_return_the_expected_values` | `crates/contract/tests/backend_metal_capability.rs` |
| `capability_device_tests::capture_failure_gives_s0_and_not_unsupported` | `backend_metal.rs` の `imp` module |
| `family_no_device_tests::a_no_above_the_ceiling_gives_the_table_values_over_the_device` | 同上 |

確かめ方（macOS。device に触らない）: `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::imp::vulkan_only_feature_device_tests`（4 件が `ignored` と数えられる）。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | 現状と前提の確認 | #6617 |
| 2/4 | Vulkan 専用の 4 機能の行 | #6618 |
| 3/4 | 試験 | #6619 |
| 4/4 | 完了の条件の確かめ | #6620 |

## 今の値の補い（base ac9dec9b）

記録時点の表と既存の節は書き換えない。以下は base `ac9dec9b` の今の値。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「所在」の表の「表の行」の確かめ方の当たり | 4 行 → 6 行（Vulkan 専用の 4 機能の行に、ポリゴンの点の塗りと保守的ラスタライズの 2 行が加わった。Vulkan 専用の 4 機能の行は 4 行のまま。TASK-1190。[metal-raster-feature-query](metal-raster-feature-query.md)） | `grep -c 'rule: MetalRule::NoApi' crates/contract/src/backend_metal.rs` |

## 今の値の補い（base f43f41b6）

記録時点の表と既存の節は書き換えない。以下は base `f43f41b6` の今の値。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「所在」の表の「表の行」の確かめ方の当たり | 6 行 → 6 行のまま（`FEATURE_POLYGON_MODE_LINE` の行の規則は `MetalRule::VendorTable` で、`NoApi` の行は増えない。TASK-1189。[metal-polygon-line-query](metal-polygon-line-query.md)）。表全体は 13 行 → 14 行 | `grep -c 'rule: MetalRule::NoApi' crates/contract/src/backend_metal.rs` |

## 今の値の補い（base c11c5493）

記録時点の表と既存の節は書き換えない。以下は base `c11c5493` の今の値。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「所在」の表の「表の行」の確かめ方の当たり | 6 行 → 22 行（`METAL_FEATURE_TABLE` の中は 6 行のまま。別の表 `METAL_COMPUTE_EXTENSION_TABLE` の 16 行が加わった。TASK-2051） | `grep -c 'rule: MetalRule::NoApi' crates/contract/src/backend_metal.rs` |

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（TASK-1226。ポインタのみ）。
時点のコミットは `dcb853fe`（`docs/spec` の gitlink は `a4ea366e695df5511521cca2a0a9667062d22102`）。1/4〜3/4 は squash `0cf10949` として入っている。
device の要る 4 本は流していない（`--ignored` を付けない）。(2)〜(5) のコマンドは時点のコミットの作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 4 つの鍵の表の行 | `backend_metal.rs` で `rule: MetalRule::NoApi` を数え、4 つの鍵の `feature:` の行の位置を引く | 6 件（Vulkan 専用の 4 行に、ポリゴンの点の塗りと保守的ラスタライズの 2 行が加わる）。4 つの鍵の行は 4824・4829・4834・4839 |
| (2) | 試験の名前と `#[ignore]` | 7 本の関数を引き、device の要る 4 本は直前の行も見る | 7 本とも在り、device の要る 4 本の直前に `#[ignore = "touches the Metal device; run only in a dedicated device session"]` |
| (3) | device に触らない試験 | `vulkan_only_feature_tests` を 3 つの feature の組で流す | 下の出力。すべて `failed` 0 |
| (4) | device の要る 4 本 | `imp::vulkan_only_feature_device_tests` の `#[ignore` の宣言を数える（この環境ではこの module はビルドされない） | 4 件。試験は流していない |
| (5) | unsafe の個数の試験 | `backend_metal_unsafe_count` を流す | 下の出力。`failed` 0 |
| (6) | 依存の差 | 1/4〜3/4 の squash の差と `make deps-check` | 依存の manifest の差は空。`make deps-check` は ok |
| (7) | CI | 1/4〜3/4 の squash を祖先に持つ main の push の `ci.yml` の run | 祖先（`exit=0`）。run は `success`、headSha は `09c6288c…` |
| (8) | 今の値 | 4 つの鍵の行の値 | `Unsupported`・理由 `NoApi`・根拠なし。(3) の試験が通ることで確かめた |

- (1) 表の行:

    ```text
    $ grep -c 'rule: MetalRule::NoApi' crates/contract/src/backend_metal.rs
    6
    $ grep -nE 'feature: FEATURE_VULKAN_(EXTERNAL_MEMORY_(FD|WIN32|DMA_BUF)|GOOGLE_DISPLAY_TIMING),' crates/contract/src/backend_metal.rs | head -4
    4824:        feature: FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
    4829:        feature: FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32,
    4834:        feature: FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF,
    4839:        feature: FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING,
    ```

- (2) 試験の名前と `#[ignore]`:

    ```text
    5532:    fn the_no_api_rows_are_the_four_keys() {
    5550:    fn the_four_keys_are_no_api_without_evidence_for_every_capture() {
    5564:    fn only_the_four_keys_are_no_api_for_every_capture() {
    18618-        #[ignore = "touches the Metal device; run only in a dedicated device session"]
    18619:        fn external_memory_fd_is_no_api_over_the_device() {
    18626-        #[ignore = "touches the Metal device; run only in a dedicated device session"]
    18627:        fn external_memory_win32_is_no_api_over_the_device() {
    18634-        #[ignore = "touches the Metal device; run only in a dedicated device session"]
    18635:        fn external_memory_dma_buf_is_no_api_over_the_device() {
    18642-        #[ignore = "touches the Metal device; run only in a dedicated device session"]
    18643:        fn google_display_timing_is_no_api_over_the_device() {
    ```

- (3)(5) 試験の出力:

    ```text
    $ cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::vulkan_only_feature_tests
    running 3 tests
    test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 308 filtered out; finished in 0.00s
    $ cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::vulkan_only_feature_tests
    running 3 tests
    test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 350 filtered out; finished in 0.01s
    $ cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::vulkan_only_feature_tests
    running 3 tests
    test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 1237 filtered out; finished in 0.00s
    $ cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count
    running 1 test
    test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.16s
    ```

- (4) device の要る 4 本の宣言の数（`vulkan_only_feature_device_tests` の module の範囲）:

    ```text
    $ sed -n 18578,18660p crates/contract/src/backend_metal.rs | grep -c '#\[ignore'
    4
    ```

- (6) 依存の差:

    ```text
    $ git diff --name-only 0cf10949^ 0cf10949 -- Cargo.lock deps-approved.toml Cargo.toml 'crates/*/Cargo.toml'
    $ make deps-check
    [deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
    ```

- (7) CI:

    ```text
    $ git merge-base --is-ancestor 0cf10949 09c6288c; echo "exit=$?"
    exit=0
    $ gh run view 47904862219 --json conclusion,headSha,jobs --jq '{conclusion,headSha,jobs:[.jobs[]|select(.name|test("make verify|make deny"))|{name,conclusion}]}'
    {"conclusion":"success","headSha":"09c6288c07de73d78d85b19fb4dfa767cdb910d2","jobs":[{"name":"make verify (fmt + clippy + test)","conclusion":"success"},{"name":"make deny (cargo-deny)","conclusion":"success"},{"name":"make verify + build-profiles (macos-latest)","conclusion":"success"}]}
    ```
