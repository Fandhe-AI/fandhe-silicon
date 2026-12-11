# Vulkan の背後実装の f16・16bit storage・float の atomic の加算の有効化（TASK-942）の所在と本リポの現状

feature `vulkan-shader-arith` を付けたビルドだけ、Vulkan の device の作成で 3 つの機能を、物理 device が対応するときに有効にする。その所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-942。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| feature | `crates/contract/Cargo.toml` の `vulkan-shader-arith = ["backend-vulkan"]` | `feature_default_scope.rs` |
| 選び方 | `crates/contract/src/backend_vulkan/shader_arith.rs` の `select`（純粋な関数）。有効にする項目の表は同ファイルの `ITEMS` | 同ファイルの試験 |
| 下位の呼び出し | 同ファイルの `select_for`。拡張の一覧と機能の鎖の読みは `backend_vulkan/physical_features.rs` の関数を呼ぶ（`unsafe` はそちらにある） | `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count` |
| 作成の鎖 | 同ファイルの `CreateChain`（`new`・`attach`） | 同ファイルの試験 |
| 組み込み | `backend_vulkan.rs` の `open_device`。feature の裏だけ | 同ファイル |
| 試験用の欄 | `VulkanDevice` の `shader_arith`（試験のビルドと feature の下だけ。公開の口は無い） | 同ファイル |

## feature の含意

`vulkan-shader-arith` は `backend-vulkan` を含意する。`default` にも、`backend-vulkan` を含む本番の組の含意にも入らず、足した組はテスト・診断専用の feature に届かない（`feature_default_scope.rs`）。`scripts/build-profiles.sh` の `NATIVE_SETS` に、`backend-vulkan,graphics` の組へ足した 1 行がある。

## 有効にする 3 つと版の門

| 機能 | 構造体 | 門 |
| ---- | ------ | -- |
| `shaderFloat16` | `PhysicalDeviceShaderFloat16Int8Features` | 実効の版が 1.2 以上 |
| `storageBuffer16BitAccess` | `PhysicalDevice16BitStorageFeatures` | 実効の版が 1.2 以上 |
| `shaderBufferFloat32AtomicAdd` | `PhysicalDeviceShaderAtomicFloatFeaturesEXT` | 実効の版が 1.1 以上で、拡張 `VK_EXT_shader_atomic_float` が一覧にある |

- 物理 device の対応は request ごとに 1 回だけ読む。3 つは互いに独立に決まり、対応しないものがあっても残りは有効にする。作成は失敗させない。
- 拡張の構造体は、一覧で拡張を確かめた後にだけ読む。
- 拡張の一覧の取得が失敗したときは、失敗を `vk_failure` で写した `Err` として `select_for` から `open_device` へ伝え、request が失敗する（試験 `extension_list_failure_is_propagated`）。拡張が無いだけなら atomic の加算だけを有効にしない。
- 有効にしない項目: `shaderBufferFloat32Atomics`、`uniformAndStorageBuffer16BitAccess`、`shaderInt8`、64 ビットの atomic、shared・image の atomic など（試験 `only_listed_fields_are_enabled`）。

## `pNext` の鎖の組み方

- 個別の構造体を `push_next` でつなぐ。`PhysicalDeviceVulkan11Features`・`PhysicalDeviceVulkan12Features`・`PhysicalDeviceFeatures2` は作成の鎖に入れず、`pEnabledFeatures` は保つ。
- 有効にした機能が無いときは構造体を 1 つもつながない。拡張名は atomic の加算を有効にするときだけ、`VK_EXT_shader_atomic_float` の 1 つを設定する。
- 構造体と拡張名の列は `create_device` の呼び出しの間だけ生きる局所の値。
- feature `fault-injection` の timeline semaphore の構造体と同じ鎖に置ける（試験 `chain_coexists_with_timeline_features`）。

## feature を付けないビルドの不変

追加は全部 `cfg` の裏で、`DeviceCreateInfo` の組み立てと呼ぶ下位の関数は変わらない。能力の表と問合せの値、公開の型・口も変えない。

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --no-default-features \
  --features contract-core,cpu-isa,cpu-ops,backend-vulkan,graphics,vulkan-shader-arith --lib shader_arith
cargo test -p fandhe-silicon-contract --test feature_default_scope
make build-profiles
```

## device の要る試験（2/3）

どれも `#[ignore = "requires a Vulkan device"]` を付けてある。標準の流しでは走らず、ignored として数えられる。
有効にした 3 つの真偽は、試験が標準エラーに 1 行で出す。

| 試験 | 置き場 | 確かめる内容 |
| ---- | ------ | ------------ |
| `compute_device_round_trips_with_shader_arith` | `crates/contract/tests/backend_vulkan_shader_arith.rs` | feature を付けた `ComputeOnly` の `request` が device を返し、診断・確保・`upload`・`download_blocking`・`free` の往復が通る |
| `graphics_device_round_trips_with_shader_arith` | 同上（feature `graphics` の下） | 同じ往復が `Graphics` でも通る |
| `opened_device_matches_selection_from_the_same_physical_device` | `crates/contract/src/backend_vulkan/shader_arith.rs` の試験 module | 試験用の欄の組が、同じ物理 device から `select_for` で選び直した組と一致する。版の門の外の項目が偽で、有効にしない項目の欄が偽のまま |
| `reopening_keeps_the_same_shader_arith_set` | 同上 | 続けて 2 回作ると 2 回目も同じ組で、世代が増える |

往復の戻りの確認は feature `native-blocking-wait` の下だけで流れる。`tests/` の試験は `[[test]]` の `required-features` が `backend-vulkan` と `vulkan-shader-arith`。

ignored の数え方（`--ignored` は付けない）:

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,vulkan-shader-arith,native-blocking-wait,graphics \
  --test backend_vulkan_shader_arith
cargo test -p fandhe-silicon-contract --features backend-vulkan,vulkan-shader-arith --lib shader_arith
```

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-942。ポインタのみ）。

### device に触らない試験

```sh
cargo test -p fandhe-silicon-contract --no-default-features \
  --features contract-core,cpu-isa,cpu-ops,backend-vulkan,graphics,vulkan-shader-arith --lib shader_arith
cargo test -p fandhe-silicon-contract --all-features --lib shader_arith
```

- 出力の見方: 末尾の `test result:` の行が `ok` で、`failed` が 0 なら通っている。device の要る試験は `ignored` に数えられる。
- 1 本目の組には `fault-injection` が無い。`chain_coexists_with_timeline_features` は feature `fault-injection` の下にあるので、流れるのは `--all-features` の行だけ。
- 版の門・拡張の有無・拡張の一覧の失敗の伝播・有効にしない項目の試験は、device に触れず `shader_arith` の試験 module で流れる。

### device の要る試験の流し方

Vulkan の device がある環境でだけ流す。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,vulkan-shader-arith,native-blocking-wait,graphics \
  --test backend_vulkan_shader_arith -- --ignored
cargo test -p fandhe-silicon-contract --features backend-vulkan,vulkan-shader-arith \
  --lib shader_arith -- --ignored --nocapture
```

- 1 本目は `compute_device_round_trips_with_shader_arith` と `graphics_device_round_trips_with_shader_arith`。往復の戻りの確認は `native-blocking-wait` の下で流れる。
- 2 本目は `opened_device_matches_selection_from_the_same_physical_device` と `reopening_keeps_the_same_shader_arith_set`。`--nocapture` を付けると、標準エラーに `shader_float16=… storage_buffer_16bit_access=… shader_buffer_float32_atomic_add=…` の 1 行を出す。この 3 つの真偽が、その device で有効にした組。
- 出力の見方: `test result:` が `ok` で `failed` が 0。device が無い環境では作成が失敗するので、通るかどうかは device の有無に依る。

### `make build-profiles` の見方

標準エラーに出る `[build-profiles.sh] cargo …` の行から、次の 3 行を探す。

```text
cargo build -p fandhe-silicon-contract --no-default-features --features contract-core,cpu-isa,cpu-ops,backend-vulkan,graphics,vulkan-shader-arith
cargo clippy -p fandhe-silicon-contract --all-targets --no-default-features --features contract-core,cpu-isa,cpu-ops,backend-vulkan,graphics,vulkan-shader-arith -- -D warnings
cargo test -p fandhe-silicon-contract --no-default-features --features contract-core,cpu-isa,cpu-ops,backend-vulkan,graphics,vulkan-shader-arith
```

- build と clippy（`--all-targets` と `-- -D warnings` 付き）は、各行の後にエラーと警告が出ていなければ通っている。test は各 `test result:` が `ok`。
- 全 feature の行（`--all-features`）にもこの feature が入るので、`make verify` でも同じ試験が流れる。
