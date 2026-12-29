# Metal の背後実装のポリゴンの線描きの問合せの値の試験（TASK-1189）の所在と本リポの現状

TASK-1189 の作業のうち、Metal の背後実装の `Capabilities::query`・`query_ex` がポリゴンの線描きの機能に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。能力の表と問合せは [metal-capability-query](metal-capability-query.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1189。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 表の行 | `crates/contract/src/backend_metal.rs` の `METAL_FEATURE_TABLE` の 1 行。規則は `MetalRule::VendorTable`、`source` は `Metal API reference objc2-metal 0.3.2: MTLTriangleFillMode` | `grep -n 'FEATURE_POLYGON_MODE_LINE' crates/contract/src/backend_metal.rs` |
| 規則の当て方 | 同じファイルの `metal_evaluate`（`metal_capability_of` から呼ばれる）。`MetalRule::VendorTable` は欄を持たず、捕捉した値を読まない | `grep -n 'MetalRule::VendorTable =>' crates/contract/src/backend_metal.rs` |
| device に触らない試験 | `backend_metal.rs` の `polygon_line_feature_tests` module の 4 本（どの OS でも流れる） | 下の「device に触らない試験」 |
| device の要る試験 | `backend_metal.rs` の `imp` module の `polygon_line_feature_device_tests` の 1 本（macOS でだけビルドされる） | 下の「device の要る試験（2/3）」 |
| 既存の試験の直し | `capability_tests::s3_is_returned_only_for_probed_keys_when_s2_holds` の、probe なし・全不通過の期待を、この鍵の分だけ `S1` の完全一致に分けた（ほかの鍵は変えていない） | 同名の試験を読む |

## 行（1/3）

`metal_capability_of`（`MetalDevice` の `query`・`query_ex` が呼ぶ）は、次の鍵に、device を作る時点で捕捉した Apple の GPU family を読まずに答える。捕捉の失敗でも値は変わらない。

| 鍵 | level | 理由 | 根拠 |
| -- | ----- | ---- | ---- |
| `FEATURE_POLYGON_MODE_LINE` | `S1` | なし | `StaticVendorTable` |

この鍵は前は表に行が無く、`Unsupported`・`UnknownFeature` を返していた。ほかの鍵の値は変わらない。

### device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `polygon_line_feature_tests::polygon_mode_line_has_one_vendor_table_row` | 表の行が 1 つで規則が `MetalRule::VendorTable`、`source` の字句、`MetalRule::VendorTable` の行がこの 1 行だけ、`Cargo.toml` の `objc2-metal` が `=0.3.2` |
| `polygon_line_feature_tests::polygon_mode_line_is_s1_vendor_table_for_every_capture` | 捕捉の失敗・Apple の family なし・世代 1〜9 のどれでも、また probe なし・全不通過・全通過のどれでも `S1`・理由なし・`StaticVendorTable` |
| `polygon_line_feature_tests::only_polygon_mode_line_returns_s1_or_vendor_table` | 機能・downlevel・上限・形式の全鍵のうち、`S1` か `StaticVendorTable` を返すのはこの鍵だけ |
| `polygon_line_feature_tests::other_rows_keep_their_values` | ポリゴンの点の塗り・保守的ラスタライズの 2 鍵は変わらず、ほかの行の値は規則の評価と一致する |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::polygon_line_feature_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::polygon_line_feature_tests
cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::polygon_line_feature_tests
```

どれも `4 passed; 0 failed; 0 ignored` になる。

## device の要る試験（2/3）

`#[ignore = "touches the Metal device; run only in a dedicated device session"]` が付き、既定では流れない。
`MetalDeviceProvider::request`（`ComputeOnly`。feature `graphics` のビルドでは `Graphics` も）で開いた device で、`query_ex` が `S1`・理由なし・`StaticVendorTable`、`query` が `S1` であることを照らし、プロファイルごとに `query: profile=<プロファイル> feature=<鍵> level=<段階> reason=<理由> evidence=<根拠>` の 1 行を標準出力に出す。

| 試験 | 鍵 |
| ---- | -- |
| `polygon_line_feature_device_tests::polygon_mode_line_is_s1_vendor_table_over_the_device` | `FEATURE_POLYGON_MODE_LINE` |

確かめ方（macOS。device に触らない）: `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::imp::polygon_line_feature_device_tests`（1 件が `ignored` と数えられる）。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1189。ポインタのみ）。
時点のコミットは `c6e05c19`（`docs/spec` の gitlink は `c4ee3ed818c59c8c453ffd15c8642bbc4910c2cb`）。1/3 の squash は `f43f41b6`、2/3 の squash は `c6e05c19`。
device の要る 1 本は流していない（`--ignored` を付けない）。(3) のコマンドは `43c24a1a`（`c6e05c19` の後の main）の作業木で流した。`polygon_line_feature_tests` は `c6e05c19` から変わっていない。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言の数 | `backend_metal.rs` の行頭の `#[test]`・`#[ignore` を 3 点で数える | `#[test]` は 755 → 759 → 760、`#[ignore` は 254 → 254 → 255 |
| (2) | 試験の名前と `#[ignore]` | 6 本の関数を `c6e05c19` の `backend_metal.rs` で引き、device の要る 1 本は直前の行も見る | 6 本とも在り、device の要る 1 本の直前に `#[ignore = "touches the Metal device; run only in a dedicated device session"]` |
| (3) | device に触らない試験 | `polygon_line_feature_tests` を 3 つの feature の組で、unsafe の個数の試験を流す | 下の出力。すべて `failed` 0、終了コード 0 |
| (4) | unsafe の差 | 3 点の `unsafe` を含む行の数と、1/3 の前から 2/3 までの `crates` の差の `unsafe` を含む行 | 3 点とも 28、差の行は 0 |
| (5) | 依存と crates の差 | 1/3・2/3 の各 squash の差 | 依存・`crates/core`・`crates/contract/Cargo.toml`・`crates/contract/tests` の差は空。`crates` の差は `crates/contract/src/backend_metal.rs` だけ。`make deps-check` は ok |
| (6) | CI | 2/3 の squash の push の `ci.yml` の run | 1/3 の squash は 2/3 の squash の祖先（`exit=0`）。run は `success`、headSha は `c6e05c19…` |

行の値を試験の名前で引いた結果（device の要る 1 本は流していないので `ignored`）。

| 照らす値 | 試験 | 結果 |
| -------- | ---- | ---- |
| 表の行が 1 つで規則 `MetalRule::VendorTable`・`source` の字句・`objc2-metal` が `=0.3.2` | `polygon_line_feature_tests::polygon_mode_line_has_one_vendor_table_row` | ok |
| 全捕捉・全 probe で `S1`・理由なし・`StaticVendorTable` | `polygon_line_feature_tests::polygon_mode_line_is_s1_vendor_table_for_every_capture` | ok |
| `S1`・`StaticVendorTable` を返す鍵がこの鍵だけ | `polygon_line_feature_tests::only_polygon_mode_line_returns_s1_or_vendor_table` | ok |
| ほかの行の値が変わらない | `polygon_line_feature_tests::other_rows_keep_their_values` | ok |
| 開いた device の `query_ex`・`query` | `imp::polygon_line_feature_device_tests::polygon_mode_line_is_s1_vendor_table_over_the_device` | ignored |
| probe の試験の期待をこの鍵の分だけ `S1` に分けた | `capability_tests::s3_is_returned_only_for_probed_keys_when_s2_holds` | 宣言の行だけ (2) で確認（この確かめでは流していない） |

- (1) 試験の宣言の数（`f43f41b6^`・`f43f41b6`・`c6e05c19` の順。各コミットの `backend_metal.rs` に当てた出力）:

    ```text
    $ grep -c '^[[:space:]]*#\[test\]'
    755
    759
    760
    $ grep -c '^[[:space:]]*#\[ignore'
    254
    254
    255
    ```

- (2) 試験の名前（`c6e05c19` の `backend_metal.rs` の行番号）:

    ```text
    7279:    fn s3_is_returned_only_for_probed_keys_when_s2_holds() {
    8456:    fn polygon_mode_line_has_one_vendor_table_row() {
    8477:    fn polygon_mode_line_is_s1_vendor_table_for_every_capture() {
    8504:    fn only_polygon_mode_line_returns_s1_or_vendor_table() {
    8524:    fn other_rows_keep_their_values() {
    26296:        fn polygon_mode_line_is_s1_vendor_table_over_the_device() {
    ```

    26296 行の直前の 26295 行が `#[ignore = "touches the Metal device; run only in a dedicated device session"]`。

- (3) device に触らない試験（`grep -E '^(test backend_metal|running|test result:)'` で絞った出力）:

    ```text
    $ cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::polygon_line_feature_tests
    test backend_metal::polygon_line_feature_tests::polygon_mode_line_has_one_vendor_table_row ... ok
    test backend_metal::polygon_line_feature_tests::polygon_mode_line_is_s1_vendor_table_for_every_capture ... ok
    test backend_metal::polygon_line_feature_tests::other_rows_keep_their_values ... ok
    test backend_metal::polygon_line_feature_tests::only_polygon_mode_line_returns_s1_or_vendor_table ... ok
    test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 377 filtered out; finished in 0.00s
    $ cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::polygon_line_feature_tests
    test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 447 filtered out; finished in 0.00s
    $ cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::polygon_line_feature_tests
    test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 1545 filtered out; finished in 0.00s
    $ cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count
    test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.11s
    ```

- (4) unsafe の差:

    ```text
    $ git show <commit>:crates/contract/src/backend_metal.rs | grep -c unsafe    # f43f41b6^ / f43f41b6 / c6e05c19
    28
    28
    28
    $ git diff -U0 f43f41b6^ c6e05c19 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
    0
    ```

- (5) 依存と crates の差（`<squash>` は `f43f41b6` と `c6e05c19` のそれぞれ）:

    ```text
    $ git diff --stat <squash>^ <squash> -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/Cargo.toml crates/contract/tests
    $ git diff --name-only <squash>^ <squash> -- crates
    crates/contract/src/backend_metal.rs
    $ make deps-check
    [deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
    ```

- (6) CI:

    ```text
    $ git merge-base --is-ancestor f43f41b6 c6e05c19; echo "exit=$?"
    exit=0
    $ gh run view 48212752313 --json conclusion,headSha,jobs --jq '{conclusion,headSha,jobs:[.jobs[]|select(.name|test("make verify|make deny"))|{name,conclusion}]}'
    {"conclusion":"success","headSha":"c6e05c192f005f2d12bbf6155bd0534b7f7c20a5","jobs":[{"conclusion":"success","name":"make deny (cargo-deny)"},{"conclusion":"success","name":"make verify (fmt + clippy + test)"},{"conclusion":"success","name":"make verify + build-profiles (macos-latest)"}]}
    ```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 規則と行 | #6463 |
| 2/3 | device の要る試験 | #6464 |
| 3/3 | 完了の条件の確かめ | #6469 |

## 今の値の補い（TASK-1166）

記録時点の表と既存の節は書き換えない。`FEATURE_POLYGON_MODE_LINE` の値は変わらない。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「device に触らない試験」の表と「完了の条件の確かめ（3/3）」の表の、`MetalRule::VendorTable` の行と、`S1`・`StaticVendorTable` を返す鍵 | この鍵の 1 つ → `FEATURE_SHADER_EARLY_DEPTH_TEST` を足した 2 つ | `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::polygon_line_feature_tests` |
| 試験の名前 `only_polygon_mode_line_returns_s1_or_vendor_table` | → `only_the_vendor_table_keys_return_s1_or_vendor_table` | 同上 |
