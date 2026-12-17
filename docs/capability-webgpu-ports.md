# WebGPU の口に当たる能力の問合せの行の所在と現状の事実（TASK-155）

本リポのコードと公開テストから観測できる事実だけを記録する。記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-155。ポインタのみ）。

## 所在

| 物 | 場所 | 内容 |
| -- | ---- | ---- |
| 鍵 2 件 | `crates/core/src/capability.rs` の `WEBGPU_DEVICE_PORT`・`WEBGPU_HANDLE_PORT` | `FeatureId`。文字列は定数の定義を正とする |
| 返す値 | 同 `WEBGPU_PORT_UNSUPPORTED` | 段階 `Unsupported`・理由 `NoApi`・根拠なし |
| 共通の検査 | `crates/core/src/capability_rule.rs` の `check_webgpu_ports`（feature `test-support`） | 2 件の鍵で `query` と `query_ex` が上の値かを確かめ、違反を全部返す |

上の 3 件は定数で、関数ではない。

## 対応するテスト

`crates/core/tests/capability_webgpu_ports.rs`（`cargo test -p fandhe-silicon-core --features test-support --test capability_webgpu_ports`）。行ごとのテストが、鍵と値、共通の規則（`check_query`）の通過、行の欠落（`S0`）・理由違い・根拠付き・`query` と `query_ex` の食い違い（違反の中身を含む）・`query` だけ `Unsupported` を返す実装の拒否を確かめる。

## 現状

- 2 件の鍵に上の値を求める規則を `check_webgpu_ports` が確かめる。core の試験は表を持つスタブ（`CapabilityTable`）などの実装に当てる。試験用の device（`StubDevice`）も 2 つの鍵に同じ値を返し、この検査を通す
- 公開の名前の検査 `scripts/public-api-webgpu-check.sh` の範囲は [public-api-webgpu-check](public-api-webgpu-check.md) に従う

## Metal の背後実装の返し（1/5）

| 物 | 場所 | 内容 |
| -- | ---- | ---- |
| 分岐 | `crates/contract/src/backend_metal.rs` の `metal_capability_of` の最初の文 | 2 件の鍵のとき、表と捕捉の値を読まずに `WEBGPU_PORT_UNSUPPORTED` を返す |
| 経路 | 同 `MetalDevice` の `query`・`query_ex` | どちらも上の関数を通る（probe の結果は `Unsupported` を変えない） |

2 件の鍵は鍵の一覧（機能・downlevel・上限・形式）の外にあり、機能の表・形式の鍵の表・compute の拡張の表・表示先の表・probe の登録の表のどれにも行を持たない。

device に触れない試験（どの OS でも流れる）。

| 試験（`backend_metal::webgpu_port_tests::`） | 内容 |
| -------------------------------------------- | ---- |
| `webgpu_ports_return_the_unsupported_value_for_every_capture` | 捕捉の値のすべて（捕捉の失敗・family なし・世代 1〜9、それぞれ BC 圧縮の有無）と probe の 3 通り（なし・全通過・全不通過）で、2 件の鍵が `WEBGPU_PORT_UNSUPPORTED` と等しい |
| `webgpu_ports_are_outside_every_key_list_and_table` | 2 件の鍵が 4 つの鍵の一覧と 3 つの表と probe の登録の表のどこにも無い |
| `webgpu_ports_pass_the_common_check` | feature `test-support` のとき、上の捕捉の値と probe の組すべてで `check_webgpu_ports` が `Ok` |

device の要る試験は `crates/contract/tests/backend_metal_capability.rs` の `webgpu_ports_return_the_unsupported_value_over_the_device`。macOS でだけビルドされ、`#[ignore = "touches the Metal device; run only in a dedicated device session"]` が付くので既定では流れない。

確かめ方。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::webgpu_port_tests
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib backend_metal::webgpu_port_tests
```

## Vulkan の背後実装の返し（2/5）

| 物 | 場所 | 内容 |
| -- | ---- | ---- |
| 分岐 | `crates/contract/src/backend_vulkan.rs` の `vulkan_capability_of` の最初の文 | 2 件の鍵のとき、表と捕捉の値を読まずに `WEBGPU_PORT_UNSUPPORTED` を返す |
| 経路 | 同 `VulkanDevice` の `query`・`query_ex` | どちらも上の関数を通る |

2 件の鍵は鍵の一覧（機能・downlevel・上限・形式）の外にあり、機能の表・表示先の表・形式の鍵の表のどれにも行を持たない。

device に触れない試験（どの OS でも流れる）。捕捉の値は、捕捉なし・版 1.0／1.1／1.3 と subgroup の 3 通りの組、およびそれぞれの形式の捕捉 2 通り。

| 試験（`backend_vulkan::tests::`） | 内容 |
| --------------------------------- | ---- |
| `webgpu_ports_return_the_unsupported_value_for_every_capture` | 捕捉の値のすべてで、2 件の鍵が `WEBGPU_PORT_UNSUPPORTED` と等しい |
| `webgpu_ports_are_outside_every_key_list_and_table` | 2 件の鍵が 4 つの鍵の一覧と 3 つの表のどこにも無く、形式の問合せも `None` を返す |
| `webgpu_ports_pass_the_common_check` | feature `test-support` のとき、上の捕捉の値のすべてで `check_webgpu_ports` が `Ok` |

device の要る試験は `crates/contract/tests/backend_vulkan_capability.rs` の `webgpu_ports_return_the_unsupported_value_over_the_device`。`#[ignore = "requires a Vulkan device"]` が付くので既定では流れない。

確かめ方。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests::webgpu_ports
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib backend_vulkan::tests::webgpu_ports
```

## CUDA の背後実装の返し（3/5）

| 物 | 場所 | 内容 |
| -- | ---- | ---- |
| 分岐 | `crates/contract/src/backend_cuda.rs` の `cuda_capability_of` の最初の文 | 2 件の鍵のとき、表と捕捉の値と probe を読まずに `WEBGPU_PORT_UNSUPPORTED` を返す |
| 経路 | 同 `CudaDevice` の `query`・`query_ex` | どちらも上の関数を通る |

2 件の鍵は鍵の一覧（機能・downlevel・上限・形式）の外にあり、`CUDA_FEATURE_TABLE` にも probe の登録の表にも行を持たない。

device に触れない試験（どの OS でも流れる）。捕捉の値は、compute capability 6 値とホストメモリのマップの属性 3 値の組、および probe の 3 通り（捕捉なし・全通過・全不通過）。

| 試験（`backend_cuda::capability_list_tests::`） | 内容 |
| ---------------------------------------------- | ---- |
| `webgpu_ports_return_the_unsupported_value_for_every_capture` | 捕捉の値のすべてで、2 件の鍵が `WEBGPU_PORT_UNSUPPORTED` と等しい |
| `webgpu_ports_are_outside_every_key_list_and_table` | 2 件の鍵が 4 つの鍵の一覧と、機能の表・probe の表のどこにも無い |
| `webgpu_ports_pass_the_common_check` | feature `test-support` のとき、上の捕捉の値のすべてで `check_webgpu_ports` が `Ok` |

device の要る試験は `crates/contract/tests/backend_cuda_capability.rs` の `webgpu_ports_return_the_unsupported_value_over_the_device`。`#[ignore = "requires a CUDA device"]` が付くので既定では流れない。

確かめ方。

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::capability_list_tests::webgpu_ports
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::capability_list_tests::webgpu_ports
```

## 完了の条件の確かめ（5/5）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-155。ポインタのみ）。
時点のコミットは `1c083365`（`docs/spec` の gitlink は `c4ee3ed818c59c8c453ffd15c8642bbc4910c2cb`）。1/5 の squash は `792c0c6a`、2/5 は `c49da94b`、3/5 は `8e3d5052`、4/5 は `a3727a7c`。
device の要る 3 本は流していない（`--ignored` を付けない）。コマンドは時点のコミットの作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 3 つの背後実装の先頭の分岐 | `WEBGPU_PORT_UNSUPPORTED` と 2 つの鍵の名前を `crates/contract/src` で `git grep` し、3 つの問合せの関数の先頭を引く | 3 ファイル（`backend_metal.rs`・`backend_vulkan.rs`・`backend_cuda.rs`）だけに当たり、各関数の最初の文が 2 つの鍵の分岐 |
| (2) | 表の行数 | 1/5・2/5・3/5 の各 squash の前後で、`METAL_FEATURE_TABLE`・`VULKAN_FEATURE_TABLE`・`CUDA_FEATURE_TABLE` の配列の長さを引く | Metal は 13 → 13、Vulkan は 5 → 5、CUDA は 16 → 16 |
| (3) | device に触らない試験 | `webgpu_ports` の 3 本ずつを 3 つの feature の組と `--all-features` で流す | 下の出力。Metal・Vulkan・CUDA の組は 3 本ずつ、`--all-features` は 9 本。すべて `failed` 0 |
| (4) | device の要る試験の宣言 | `webgpu_ports_return_the_unsupported_value_over_the_device` を `crates/contract/tests` で `git grep` する | 3 ファイルに 1 本ずつ在り、直前の行が `#[ignore = "…"]` |
| (5) | unsafe の個数の試験 | `backend_metal_unsafe_count`・`backend_vulkan_unsafe_count`・`backend_cuda_unsafe_count` を流す | 3 本とも `ok` |
| (6) | 依存と crates の差 | 1/5・2/5・3/5 の各 squash の `Cargo.lock`・`deps-approved.toml`・`Cargo.toml`・`crates/*/Cargo.toml` の差。時点のコミットで `make deps-check` | 差は空。`make deps-check` は `ok` |
| (7) | 公開面の検査（Linux） | 時点のコミットで `make public-api-webgpu-check` | `ok:` の行が出て、`record:` の行の `webgpu_names_total` は 0 |
| (8) | 公開面の検査（macOS） | main の push の CI の run で、`verify-macos` の job の `make public-api-webgpu-check` のステップ | `success`。run は `48084118353`、headSha は `5076d4eea94d53f2eb6a607dcd22e819c547dccd` |
| (9) | CI | (8) の run の `conclusion` と、4/5 の squash との祖先の関係 | `a3727a7c` は headSha の祖先（`exit=0`）、headSha は時点のコミットの祖先（`exit=0`）。`conclusion` は `success` |
| (10) | 今の値 | 2 つの鍵が `WEBGPU_PORT_UNSUPPORTED` と等しいことは (3) の試験が通ることで示す | (3) の 9 本はすべて `ok` |

- (1) 先頭の分岐（時点のコミットの出力。問合せの関数の宣言の行を併せて置く）:

    ```text
    $ git grep -n 'if feature == WEBGPU_DEVICE_PORT || feature == WEBGPU_HANDLE_PORT' -- crates/contract/src
    crates/contract/src/backend_cuda.rs:1087:    if feature == WEBGPU_DEVICE_PORT || feature == WEBGPU_HANDLE_PORT {
    crates/contract/src/backend_metal.rs:6763:    if feature == WEBGPU_DEVICE_PORT || feature == WEBGPU_HANDLE_PORT {
    crates/contract/src/backend_vulkan.rs:768:    if feature == WEBGPU_DEVICE_PORT || feature == WEBGPU_HANDLE_PORT {
    $ git grep -n 'return WEBGPU_PORT_UNSUPPORTED' -- crates/contract/src
    crates/contract/src/backend_cuda.rs:1088:        return WEBGPU_PORT_UNSUPPORTED;
    crates/contract/src/backend_metal.rs:6764:        return WEBGPU_PORT_UNSUPPORTED;
    crates/contract/src/backend_vulkan.rs:769:        return WEBGPU_PORT_UNSUPPORTED;
    関数の宣言: backend_metal.rs:6759（metal_capability_of）・backend_vulkan.rs:764（vulkan_capability_of）・backend_cuda.rs:1086（cuda_capability_of）
    ```

- (2) 表の配列の長さ（各 squash の `^` と本体の `backend_<名前>.rs` に `grep -oE 'static [A-Z]+_FEATURE_TABLE: \[FeatureRow<[A-Za-z]*>; [0-9]+\]'` を当てた出力。前後で同じ）:

    ```text
    792c0c6a^  static METAL_FEATURE_TABLE: [FeatureRow<MetalRule>; 13]
    792c0c6a   static METAL_FEATURE_TABLE: [FeatureRow<MetalRule>; 13]
    c49da94b^  static VULKAN_FEATURE_TABLE: [FeatureRow<VulkanRule>; 5]
    c49da94b   static VULKAN_FEATURE_TABLE: [FeatureRow<VulkanRule>; 5]
    8e3d5052^  static CUDA_FEATURE_TABLE: [FeatureRow<CudaRule>; 16]
    8e3d5052   static CUDA_FEATURE_TABLE: [FeatureRow<CudaRule>; 16]
    ```

- (3) device に触らない試験（`grep -E '^(running|test result:)'` で絞った出力）:

    ```text
    $ cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib backend_metal::webgpu_port_tests
    running 3 tests
    test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 483 filtered out
    $ cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib backend_vulkan::tests::webgpu_ports
    running 3 tests
    test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 232 filtered out
    $ cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::capability_list_tests::webgpu_ports
    running 3 tests
    test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 368 filtered out
    $ cargo test -p fandhe-silicon-contract --all-features --lib webgpu_ports
    running 9 tests
    test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 1489 filtered out
    ```

- (4) device の要る試験の宣言（`git grep -n -B1` の出力）:

    ```text
    crates/contract/tests/backend_cuda_capability.rs-170-#[ignore = "requires a CUDA device"]
    crates/contract/tests/backend_cuda_capability.rs:171:fn webgpu_ports_return_the_unsupported_value_over_the_device() {
    crates/contract/tests/backend_metal_capability.rs-178-#[ignore = "touches the Metal device; run only in a dedicated device session"]
    crates/contract/tests/backend_metal_capability.rs:179:fn webgpu_ports_return_the_unsupported_value_over_the_device() {
    crates/contract/tests/backend_vulkan_capability.rs-103-#[ignore = "requires a Vulkan device"]
    crates/contract/tests/backend_vulkan_capability.rs:104:fn webgpu_ports_return_the_unsupported_value_over_the_device() {
    ```

- (5) unsafe の個数の試験（`cargo test -p fandhe-silicon-contract --test <名前>` を絞った出力。対象はソースの文字列で、どの OS でも同じ結果になる）:

    ```text
    test backend_metal_unsafe_count_matches_expected ... ok
    test backend_vulkan_unsafe_count_matches_expected ... ok
    test backend_cuda_unsafe_count_matches_expected ... ok
    ```

- (6) 依存と crates の差（`git diff --name-only <squash>^ <squash> -- Cargo.lock deps-approved.toml Cargo.toml 'crates/*/Cargo.toml'` は 3 つとも出力なし）:

    ```text
    [deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
    ```

- (7) 公開面の検査（Linux。時点のコミットの出力。`record:` の行は `webgpu_names_total` の欄だけを置く）:

    ```text
    record: commit=1c083365be7185cfee32ccd6ecb18da211ccf444 … webgpu_names_total=0 …
    ok: 2 public API document(s) checked, no blocking-wait names, pipeline input ok, ext-interop ok, submit token ops ok
    ```

- (8)(9) 公開面の検査（macOS）と CI（`gh run view 48084118353 --json headSha,event,headBranch,conclusion,jobs` の出力から job と step を絞った行）:

    ```text
    headSha: 5076d4eea94d53f2eb6a607dcd22e819c547dccd  event: push  headBranch: main  conclusion: success
    job "make verify + build-profiles (macos-latest)" / step "make public-api-webgpu-check": success
    job "make deny (cargo-deny)" / step "make public-api-webgpu-check": success
    job "make deny (cargo-deny)" / step "make test-public-api-webgpu-check": success
    $ git merge-base --is-ancestor a3727a7c 5076d4eea94d53f2eb6a607dcd22e819c547dccd; echo "exit=$?"
    exit=0
    $ git merge-base --is-ancestor 5076d4eea94d53f2eb6a607dcd22e819c547dccd 1c083365be7185cfee32ccd6ecb18da211ccf444; echo "exit=$?"
    exit=0
    ```
