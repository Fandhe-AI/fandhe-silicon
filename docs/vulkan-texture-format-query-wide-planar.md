# Vulkan の形式の鍵の問合せ: `R64Uint`・`NV12`・`P010`

`R64Uint`・`NV12`・`P010` の行と機能の有効化・値の試験・完了の条件の確かめを置く。
所在と 8 ビット系は [vulkan-texture-format-query](vulkan-texture-format-query.md) にある。

## `R64Uint` の行と機能の有効化（TASK-1325 の 2/6）

`R64Uint` の 1 鍵（`texformat:R64Uint`）の行を、別の表 `TEXTURE_FORMAT_TABLE` に足した（規則 `FormatRule::Int64ImageAtomic`。表は 110 行）。

### 値の決め方

値は 3 つの捕捉が全部そろうかで決める。拡張 `VK_EXT_shader_image_atomic_int64` を物理 device が持つこと、機能 `shaderImageInt64Atomics` が真であること、`VK_FORMAT_R64_UINT` の optimal tiling の形式特性が `STORAGE_IMAGE` と `STORAGE_IMAGE_ATOMIC` の両方を含むこと。

| 状態 | 水準 | 理由 | 根拠 |
| ---- | ---- | ---- | ---- |
| 形式特性の捕捉が無い・機能の捕捉が無い（実効の版が 1.1 未満を含む） | `S0` | なし | なし |
| 3 つがそろう | `S2` | なし | `RuntimeApi` |
| 捕捉が成り立ち、拡張が無い・機能が偽・どちらかの bit が無い | `Unsupported` | `NotSupported` | `RuntimeApi` |

### 捕捉

`format_query::capture_image_int64_atomic` が、実効の版と 2 つの閉包から `Option<bool>` を作り、`CompressionFeatures` の欄 `image_int64_atomic` に入れる。

| 実効の版 | 動き |
| -------- | ---- |
| 1.1 未満（variant が 0 以外を含む） | どちらの閉包も呼ばず `None` |
| 1.1 以上 | 拡張の一覧を 1 回取る。拡張があるときだけ機能を 1 回読み、無ければ `Some(false)`。一覧の取得の失敗は `vk_failure` で写した `Err` |

形式特性の捕捉は、既存の `capture_format_features` の形式の一覧に `R64_UINT` を足して行う。保持する bit は形式の行が読む bit だけに絞る（`SampledImage` の行は `SAMPLED_IMAGE`、`R64Uint` の行は `STORAGE_IMAGE | STORAGE_IMAGE_ATOMIC`）。

下位の呼び出しは `physical_features.rs` の `device_extensions` と `read_features2` の 1 か所ずつを通る。`Features2Plan` の欄 `image_int64_atomic` を立てると、`VkPhysicalDeviceShaderImageAtomicInt64FeaturesEXT` が鎖につながれ、読んだ値が `Features2Read` の `shader_image_int64_atomics` に入る。

### 機能の有効化

`open_device` は、拡張が一覧にあり機能が真と読めた device でだけ、`VkPhysicalDeviceShaderImageAtomicInt64FeaturesEXT` を `create_device` の `pNext` につなぎ、拡張名を `device_extension_names` の列に入れる。それ以外では構造体も拡張名も渡さない。`create_device` の `// SAFETY:` の文はこの組に合わせて直した。

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `r64_uint_row_follows_extension_feature_and_both_storage_bits` | 5 状態の値と、どちらかの捕捉が無いときの `S0` |
| `r64_uint_row_ignores_bits_it_does_not_read` | 読まない bit が立っても値が変わらず、`SampledImage` の行が storage の bit に影響されない |
| `table_formats_include_r64_uint_once` | 形式特性の捕捉の一覧に `R64_UINT` が 1 回だけ入る |
| `image_int64_atomic_capture_gates_on_version_and_extension` | 版ごとの閉包の呼ばれ方・拡張が無いときに機能を読まないこと・一覧の失敗の `Err` |
| `capability_of_returns_r64_uint_values_from_the_capture` | `vulkan_capability_of` 越しの `R64Uint` の値 |
| `int64_image_atomic_extension_is_named_only_when_the_feature_is_read_true` | 拡張名が機能の真と読めたときだけ列に入ること |
| `device_extension_names_covers_sixteen_combinations` | 拡張名の列の 16 通りの組 |
| `image_int64_atomic_only_sets_just_its_own_item` | 読む範囲が自分の欄だけを立てること |

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ device_extension_names int64 physical_features
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

## `NV12`・`P010` の行と機能の有効化（TASK-1325 の 3/6）

`NV12`・`P010` の 2 鍵（`texformat:NV12`・`texformat:P010`）の行を、別の表 `TEXTURE_FORMAT_TABLE` に足した（規則 `FormatRule::YcbcrSampled`。表は 112 行）。形式は `NV12` が `G8_B8R8_2PLANE_420_UNORM`、`P010` が `G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16`。

### 値の決め方

値は 2 つの捕捉がそろうかで決める。機能 `samplerYcbcrConversion` が真であること、形式の optimal tiling の形式特性が `SAMPLED_IMAGE`・`TRANSFER_SRC`・`TRANSFER_DST` の 3 つを含むこと。

| 状態 | 水準 | 理由 | 根拠 |
| ---- | ---- | ---- | ---- |
| 形式特性の捕捉が無い・機能の捕捉が無い（実効の版が 1.1 未満を含む） | `S0` | なし | なし |
| 機能が真で、3 つの bit がそろう | `S2` | なし | `RuntimeApi` |
| 捕捉が成り立ち、機能が偽・どれかの bit が無い | `Unsupported` | `NotSupported` | `RuntimeApi` |

chroma の位置の bit は判定に使わず、保持もしない。

### 捕捉

`format_query::capture_sampler_ycbcr_conversion` が、実効の版と閉包から `Option<bool>` を作り、`CompressionFeatures` の欄 `sampler_ycbcr_conversion` に入れる。

| 実効の版 | 動き |
| -------- | ---- |
| 1.1 未満（variant が 0 以外を含む） | 閉包を呼ばず `None` |
| 1.1 以上 | 1.1 core の機能なので拡張の一覧は取らず、機能を 1 回読んで `Some(値)` |

形式特性の捕捉は、既存の `capture_format_features` の形式の一覧に 2 つの形式を足して行う。保持する bit は形式の行が読む bit だけに絞る。

下位の呼び出しは `physical_features.rs` の `read_features2` の 1 か所を通る。`Features2Plan` の欄 `sampler_ycbcr_conversion` を立てると、`VkPhysicalDeviceSamplerYcbcrConversionFeatures` が鎖につながれ、読んだ値が `Features2Read` の同名の欄に入る。

### 機能の有効化

`open_device` は、機能が真と読めた device でだけ、`VkPhysicalDeviceSamplerYcbcrConversionFeatures` を `create_device` の `pNext` につなぐ。拡張名は足さない。真と読めない device では構造体を渡さない。`create_device` の `// SAFETY:` の文はこの組に合わせて直した。

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `ycbcr_rows_follow_the_feature_and_three_bits` | 2 鍵の `S2`・bit 欠け 3 通り・機能偽の `Unsupported`、捕捉が無いときの `S0` |
| `ycbcr_rows_ignore_bits_they_do_not_read` | 読まない bit が立っても捕捉と値が変わらず、ほかの行が transfer の bit に影響されない |
| `table_formats_include_ycbcr_formats_once` | 形式特性の捕捉の一覧に 2 つの形式が 1 回ずつ入る |
| `sampler_ycbcr_capture_gates_on_version` | 版ごとの閉包の呼ばれ方 |
| `capability_of_returns_nv12_p010_values_from_the_capture` | `vulkan_capability_of` 越しの 2 鍵の値 |
| `ycbcr_feature_is_captured_only_from_1_1` | 捕捉が 1.1 以上だけであることと、拡張名の列が変わらないこと |
| `sampler_ycbcr_conversion_only_sets_just_its_own_item` | 読む範囲が自分の欄だけを立てること |

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ device_extension_names ycbcr physical_features
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

## `R64Uint`・`NV12`・`P010` の値の試験（TASK-1325 の 4/6）

`R64Uint`・`NV12`・`P010` の 3 鍵の値を、device に触らない単体試験と、公開の口だけを呼ぶ device の要る試験で確かめる。

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `r64_uint_nv12_p010_values_follow_the_capture_end_to_end` | 版・拡張の有無・機能の真偽・形式特性の bit の全部分集合から捕捉を組み、3 鍵の値が `S0`・`S2`・`Unsupported` のどれになるか。1.1 未満（variant が 0 以外を含む）は 3 鍵とも `S0` |
| `three_rows_are_s0_only_when_a_capture_is_missing` | 1.1 以上の捕捉では 3 形式がそろい、読み取った bit が何であっても、機能の欄が `Some` なら値は `S0` にならない。`S0` は形式特性の捕捉か機能の欄が無いときだけ |
| `int64_and_ycbcr_fields_do_not_reach_other_rows` | 2 つの機能の欄を `None`・`Some(false)`・`Some(true)` の 9 通りに振り、`R64Uint` は 64 ビット整数の欄だけ、`NV12`・`P010` は ycbcr の欄だけに従い、ほかの全行の値は変わらない |
| `each_unread_bit_leaves_the_three_values_unchanged` | 行が読まない bit を 1 つずつ足しても、保持する値と 3 鍵の値が変わらない |
| `common_table_checks_pass_when_the_three_rows_are_s2` | 3 行が `S2` に届く捕捉でも `check_table_queries` が通る（feature `test-support`） |
| `three_rows_reach_s2_only_when_creation_enables_their_feature` | 捕捉から求めた有効にする側の判定が真のときだけ、64 ビット整数の拡張名が拡張の列に入り、3 鍵が `vulkan_capability_of` で `S2` になる。ycbcr の拡張名は列に入らない |

### device の要る試験

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `r64_uint_nv12_p010_format_keys_pass_the_common_frame`（`tests/backend_vulkan_texture_format_query.rs`） | `query`・`query_ex`・共通の枠の検査 | 3 鍵とも `S0`・`S2`・`Unsupported` のどれかで、理由と根拠が値ごとに決まった形。値は標準出力に出す |

`#[ignore = "requires a Vulkan device"]` を付けてあり、device の無い環境では数えるだけで走らせない。テクスチャの作成は呼ばない。

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ device_extension_names three_rows ycbcr int64
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib -- format_query
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,test-support --test backend_vulkan_texture_format_query
```

device の試験のファイルは、どちらの feature の組でも `0 passed; 0 failed; 10 ignored` と数えられる。

## 完了の条件の確かめ（TASK-1325 の 6/6）

記録の正は private spec 側にある（TASK-1325。ポインタのみ）。

時点のコミット: `b806d398`

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 表の `R64Uint`・`NV12`・`P010` の 3 鍵の行 | 下の `grep -cE`（表の全体は、マクロの行と `FeatureRow { … }` の直書きの行の和） | `3`（表の全体は `109` + `8` = `117`） |
| 2 | device に触らない単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ device_extension_names three_rows ycbcr int64 physical_features` | `85 passed; 0 failed; 0 ignored` |
| 3 | `backend-vulkan` だけの組の単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib -- format_query` | `61 passed; 0 failed; 0 ignored` |
| 4 | 3 鍵の device の要る試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query`・`--features backend-vulkan,graphics,test-support` の同じ試験 | どちらも `0 passed; 0 failed; 10 ignored` |
| 5 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count` | `1 passed; 0 failed` |
| 6 | 依存の差と `deps-approved.toml` | `git diff --stat 530c6f8f^ 2e113228 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml`・`make deps-check` | 差は空・終了コード 0 |
| 7 | 4/6 の試験を含む main の push の CI | `gh run view 48803201313 --json conclusion,headSha,event,headBranch`・`git merge-base --is-ancestor 2e113228 <headSha>` | `success`・headSha `2e113228c5ce82beba9bfd3a255e25ee4a3d43bf`・event `push`・headBranch `main`・祖先の確かめは終了コード 0 |

device の要る試験は `--ignored` を付けずに流したので、`ignored` と数えられるだけで走っていない。`test result:` の `passed` は走って通った本数、`ignored` は走っていない本数を表す。

```text
$ grep -cE 'feature: TEXFORMAT_(R64_UINT|NV12|P010),' crates/contract/src/backend_vulkan/format_query.rs
3
$ grep -cE '^    ([a-z0-9_]+_)?row!\(' crates/contract/src/backend_vulkan/format_query.rs
109
$ grep -cE '^    FeatureRow \{$' crates/contract/src/backend_vulkan/format_query.rs
8
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
10
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,test-support --test backend_vulkan_texture_format_query 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
10
$ gh run view 48803201313 --json conclusion,headSha,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"2e113228c5ce82beba9bfd3a255e25ee4a3d43bf"}
```
