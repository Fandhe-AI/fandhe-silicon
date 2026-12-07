# Metal の背後実装のポリゴンの点の塗り・保守的ラスタライズの問合せの値の試験（TASK-1190）の所在と本リポの現状

TASK-1190 の作業のうち、Metal の背後実装の `Capabilities::query`・`query_ex` がポリゴンの点の塗りと保守的ラスタライズの 2 機能に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。能力の表と問合せは [metal-capability-query](metal-capability-query.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1190。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 表の行 | `crates/contract/src/backend_metal.rs` の `METAL_FEATURE_TABLE` の 2 行。規則は `MetalRule::NoApi`、`source` は `Metal API reference` | `grep -n 'FEATURE_POLYGON_MODE_POINT\|FEATURE_CONSERVATIVE_RASTERIZATION' crates/contract/src/backend_metal.rs` |
| 規則の当て方 | 同じファイルの `metal_evaluate`（`metal_capability_of` から呼ばれる）。`MetalRule::NoApi` は欄を持たず、根拠は行ごとに変わらない | `grep -n 'MetalRule::NoApi =>' crates/contract/src/backend_metal.rs` |
| device に触らない試験 | `backend_metal.rs` の `raster_feature_tests` module の 2 本（どの OS でも流れる） | 下の「device に触らない試験」 |
| device の要る試験 | `backend_metal.rs` の `imp` module の `raster_feature_device_tests` の 2 本（macOS でだけビルドされる） | 下の「device の要る試験（2/3）」 |

## 2 機能の行（1/3）

`metal_capability_of`（`MetalDevice` の `query`・`query_ex` が呼ぶ）は、次の 2 つの鍵に、device を作る時点で捕捉した Apple の GPU family を読まずに答える。捕捉の失敗でも値は変わらない。

| 鍵 | level | 理由 | 根拠 |
| -- | ----- | ---- | ---- |
| `FEATURE_POLYGON_MODE_POINT` | `Unsupported` | `NoApi` | なし |
| `FEATURE_CONSERVATIVE_RASTERIZATION` | `Unsupported` | `NoApi` | なし |

2 つの鍵は前は表に行が無く、理由が `UnknownFeature` → `NoApi` に変わった（段階と根拠は同じ）。ほかの鍵の値は変わらない。

### device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `raster_feature_tests::polygon_mode_point_is_no_api_without_evidence_for_every_capture` | `FEATURE_POLYGON_MODE_POINT` の表の行が 1 つで規則が `MetalRule::NoApi`、捕捉の失敗・Apple の family なし・世代 1〜9 のどれでも `Unsupported`・`NoApi`・根拠なし |
| `raster_feature_tests::conservative_rasterization_is_no_api_without_evidence_for_every_capture` | `FEATURE_CONSERVATIVE_RASTERIZATION` について同じ |

`MetalRule::NoApi` の行の鍵の集合を照らす `vulkan_only_feature_tests` の 3 本は、期待をこの 2 つの鍵を足した 6 つに広げてある（試験の名前は変えていない。[metal-vulkan-only-feature-query](metal-vulkan-only-feature-query.md)）。

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::raster_feature_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::raster_feature_tests
cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::raster_feature_tests
```

どれも `2 passed; 0 failed; 0 ignored` になる。

## device の要る試験（2/3）

どちらも `#[ignore = "touches the Metal device; run only in a dedicated device session"]` が付き、既定では流れない。
`MetalDeviceProvider::request`（`ComputeOnly`。feature `graphics` のビルドでは `Graphics` も）で開いた device で、`query_ex` が `Unsupported`・`NoApi`・根拠なし、`query` が `Unsupported` であることを照らし、プロファイルごとに `query: profile=<プロファイル> feature=<鍵> level=<段階> reason=<理由> evidence=<根拠>` の 1 行を標準出力に出す。

| 試験 | 鍵 |
| ---- | -- |
| `raster_feature_device_tests::polygon_mode_point_is_no_api_over_the_device` | `FEATURE_POLYGON_MODE_POINT` |
| `raster_feature_device_tests::conservative_rasterization_is_no_api_over_the_device` | `FEATURE_CONSERVATIVE_RASTERIZATION` |

確かめ方（macOS。device に触らない）: `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::imp::raster_feature_device_tests`（2 件が `ignored` と数えられる）。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1190。ポインタのみ）。
時点のコミットは `9020f5da`（`docs/spec` の gitlink は `a4ea366e695df5511521cca2a0a9667062d22102`）。1/3 の squash は `ac9dec9b`、2/3 の squash は `9020f5da`。
device の要る 2 本は流していない（`--ignored` を付けない）。(3) のコマンドは時点のコミットを作業木に取り出して流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言の数 | `backend_metal.rs` の行頭の `#[test]`・`#[ignore` を 3 点で数える | `#[test]` は 593 → 595 → 597、`#[ignore` は 216 → 216 → 218 |
| (2) | 試験の名前と `#[ignore]` | 7 本の関数を `9020f5da` の `backend_metal.rs` で引き、device の要る 2 本は直前の行も見る | 7 本とも在り、device の要る 2 本の直前に `#[ignore = "touches the Metal device; run only in a dedicated device session"]` |
| (3) | device に触らない試験 | `raster_feature_tests` を 3 つの feature の組で、`vulkan_only_feature_tests` と unsafe の個数の試験を流す | 下の出力。すべて `failed` 0 |
| (4) | 依存と crates の差 | 1/3・2/3 の各 squash の差 | 依存・`crates/core`・`crates/contract/Cargo.toml`・`crates/contract/tests` の差は空。`crates` の差は `crates/contract/src/backend_metal.rs` だけ。`unsafe` を含む行は 3 点とも 25。`make deps-check` は ok |
| (5) | CI | 2/3 の squash の push の `ci.yml` の run | 1/3 の squash は 2/3 の squash の祖先（`exit=0`）。run は `success`、headSha は `9020f5da…` |
| (6) | CI のログの試験の行 | verify の job と macOS の job のログ | device に触らない 2 本は `ok`、device の要る 2 本は macOS の job で `ignored` |

- (1) 試験の宣言の数（`ac9dec9b^`・`ac9dec9b`・`9020f5da` の順。各コミットの `backend_metal.rs` に当てた出力）:

    ```text
    $ grep -c '^[[:space:]]*#\[test\]'
    593
    595
    597
    $ grep -c '^[[:space:]]*#\[ignore'
    216
    216
    218
    ```

- (2) 試験の名前（`9020f5da` の `backend_metal.rs` の行番号）:

    ```text
    5261:    fn the_no_api_rows_are_the_four_keys() {
    5279:    fn the_four_keys_are_no_api_without_evidence_for_every_capture() {
    5293:    fn only_the_four_keys_are_no_api_for_every_capture() {
    5342:    fn polygon_mode_point_is_no_api_without_evidence_for_every_capture() {
    5348:    fn conservative_rasterization_is_no_api_without_evidence_for_every_capture() {
    17950:        #[ignore = "touches the Metal device; run only in a dedicated device session"]
    17951:        fn polygon_mode_point_is_no_api_over_the_device() {
    17958:        #[ignore = "touches the Metal device; run only in a dedicated device session"]
    17959:        fn conservative_rasterization_is_no_api_over_the_device() {
    ```

- (3) device に触らない試験（`grep -E '^(running|test result:)'` で絞った出力）:

    ```text
    $ cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::raster_feature_tests
    running 2 tests
    test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 301 filtered out; finished in 0.00s
    $ cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::raster_feature_tests
    running 2 tests
    test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 343 filtered out; finished in 0.00s
    $ cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::raster_feature_tests
    running 2 tests
    test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 1214 filtered out; finished in 0.00s
    $ cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::vulkan_only_feature_tests
    running 3 tests
    test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 1213 filtered out; finished in 0.00s
    $ cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count
    running 1 test
    test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s
    ```

- (4) 依存と crates の差（`<squash>` は `ac9dec9b` と `9020f5da` のそれぞれ）:

    ```text
    $ git diff --stat <squash>^ <squash> -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/Cargo.toml crates/contract/tests
    $ git diff --name-only <squash>^ <squash> -- crates
    crates/contract/src/backend_metal.rs
    $ make deps-check
    [deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
    ```

- (5) CI:

    ```text
    $ git merge-base --is-ancestor ac9dec9b 9020f5da; echo "exit=$?"
    exit=0
    $ gh run list --branch main --event push --commit 9020f5da20d709a984a3a3d46b370deb5df08235 --workflow ci.yml --json databaseId --jq '.[].databaseId'
    47808316062
    $ gh run view 47808316062 --json conclusion,headSha,jobs --jq '{conclusion,headSha,jobs:[.jobs[]|select(.name|test("make verify|make deny"))|{name,conclusion}]}'
    {"conclusion":"success","headSha":"9020f5da20d709a984a3a3d46b370deb5df08235","jobs":[{"conclusion":"success","name":"make deny (cargo-deny)"},{"conclusion":"success","name":"make verify (fmt + clippy + test)"},{"conclusion":"success","name":"make verify + build-profiles (macos-latest)"}]}
    ```

- (6) CI のログの試験の行（feature の組ごとに同じ行が複数回出るので、名前と結果で数えた。verify の job 146591985808、macOS の job 146592327642）:

    ```text
    $ gh run view --job 146591985808 --log | grep -oE 'raster_feature_(device_)?tests::[a-z_]+ \.\.\. (ok|ignored, touches the Metal device; run only in a dedicated device session)' | sort | uniq -c
          8 raster_feature_tests::conservative_rasterization_is_no_api_without_evidence_for_every_capture ... ok
          8 raster_feature_tests::polygon_mode_point_is_no_api_without_evidence_for_every_capture ... ok
    $ gh run view --job 146592327642 --log | grep -oE 'raster_feature_(device_)?tests::[a-z_]+ \.\.\. (ok|ignored, touches the Metal device; run only in a dedicated device session)' | sort | uniq -c
          8 raster_feature_device_tests::conservative_rasterization_is_no_api_over_the_device ... ignored, touches the Metal device; run only in a dedicated device session
          8 raster_feature_device_tests::polygon_mode_point_is_no_api_over_the_device ... ignored, touches the Metal device; run only in a dedicated device session
          8 raster_feature_tests::conservative_rasterization_is_no_api_without_evidence_for_every_capture ... ok
          8 raster_feature_tests::polygon_mode_point_is_no_api_without_evidence_for_every_capture ... ok
    ```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 2 機能の行 | #6472 |
| 2/3 | device の要る試験 | #6473 |
| 3/3 | 完了の条件の確かめ | #21685 |
