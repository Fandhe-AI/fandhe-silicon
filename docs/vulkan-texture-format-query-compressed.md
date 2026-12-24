# Vulkan の形式の鍵の問合せ: BC 系・ETC2・EAC・ASTC

BC 系・ETC2・EAC・ASTC の行と機能の有効化・値の試験・完了の条件の確かめを置く。
所在と 8 ビット系は [vulkan-texture-format-query](vulkan-texture-format-query.md) にある。

## BC 系 14 形式の行と機能の有効化（TASK-1326 の 1/4）

BC 系 14 形式の鍵（`texformat:Bc1RgbaUnorm`・`Bc1RgbaUnormSrgb`・`Bc2RgbaUnorm`・`Bc2RgbaUnormSrgb`・`Bc3RgbaUnorm`・`Bc3RgbaUnormSrgb`・`Bc4RUnorm`・`Bc4RSnorm`・`Bc5RgUnorm`・`Bc5RgSnorm`・`Bc6hRgbUfloat`・`Bc6hRgbFloat`・`Bc7RgbaUnorm`・`Bc7RgbaUnormSrgb`）の行を、別の表 `TEXTURE_FORMAT_TABLE`（57 行）に足した。

### 値の決め方

値は物理 device の機能 `textureCompressionBC` の真偽だけで決める。形式特性は読まず、`FormatSnapshot` にも入らない。機能の値は `open_device` が既に呼ぶ `vkGetPhysicalDeviceFeatures` の結果から取るので、下位の呼び出しは増えない。`query` は下位の API を呼ばない。

| 状態 | 水準 | 理由 | 根拠 |
| ---- | ---- | ---- | ---- |
| 捕捉が無い | `S0` | なし | なし |
| 機能が真 | `S2` | なし | `RuntimeApi` |
| 機能が偽 | `Unsupported` | `NotSupported` | `RuntimeApi` |

14 鍵は同じ捕捉から同じ値を返す。

### 部品

| 部品 | 役割 |
| ---- | ---- |
| `CompressionFeatures`（欄 `bc`） | 物理 device の圧縮形式の機能の真偽。`CapabilitySnapshot` の欄 `compression` に入る |
| `CompressionKind`（`Bc`） | 圧縮形式の行が読む機能の種類 |
| `FormatRule::Compression` | 圧縮形式の行の規則 |
| `compression_features_of` | 物理 device の機能の組から `CompressionFeatures` を作る純粋な関数 |

### 機能の有効化

`EnabledFeatures`・`enabled_features`・`to_vk_features` は、物理 device が `textureCompressionBC` に対応するときだけこの機能を立てて `create_device` に渡す。対応しない物理 device では立てない。立てる欄は物理 device が対応すると答えた欄の部分集合で、`create_device` の `// SAFETY:` にその旨を書いた。unsafe の個数は変わらない。

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `bc_rows_are_the_fourteen_keys` | 圧縮形式の行の鍵が 14 形式の鍵と一致し、鍵ごとに行が 1 つ |
| `bc_values_follow_the_feature_only` | 14 鍵が捕捉なしで `S0`、機能が真で `S2`、偽で `Unsupported`。形式特性の捕捉に影響されない |
| `bc_rows_do_not_add_format_properties_reads` | 形式特性を読む形式は 43 のまま |
| `compression_features_follow_the_physical_feature` | `compression_features_of` が機能の真偽を `bc` に写す |
| `capability_of_returns_the_bc_values_from_the_compression_feature` | `vulkan_capability_of` 越しの 14 鍵の値 |
| `enabled_features_follow_the_physical_support` | `texture_compression_bc` の有効化 |

直した試験: 形式特性の行だけを回すように絞った試験（`table_keys_are_the_listed_formats` の行数 57 を含む）と `common_table_checks_pass_for_every_capture_state`（機能の 3 状態を加えた）。

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ enabled_features
cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count
```

## BC 系 14 鍵の値の試験（TASK-1326 の 2/4）

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `bc_keys_are_the_fourteen_constants` | 14 鍵が定数 14 個と一致し、鍵の一覧にあり、表に 1 行だけで規則が BC。形式との組も一致する |
| `bc_keys_answer_the_same_value_in_every_state` | 形式特性の捕捉 4 状態と機能の 3 状態の各組で 14 鍵が同じ値を返し、値は機能だけで決まる |
| `bc_keys_pass_the_common_table_checks` | 14 行が共通の表の検査（鍵・問合せ）を機能 3 状態と捕捉 3 状態で通る（feature `test-support`） |
| `compression_state_does_not_change_the_sampled_rows` | 機能の状態を変えても、形式特性の 43 行と表に行の無い鍵の値は変わらない |
| `capability_of_keeps_existing_values_for_every_compression_state` | `vulkan_capability_of` 越しに、BC 以外の鍵の値が機能の状態に影響されない |
| `enabled_features_cover_the_four_support_combinations` | 2 つの機能の対応の有無 4 通りで、有効にする欄が物理 device の値に従い、ほかの欄は立てない |

### device の要る試験

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `bc_format_keys_answer_one_runtime_value` | 公開の `query`・`query_ex` と共通の検査の関数 | 14 鍵が 1 つの値を返し、その値が `S2` か `Unsupported`（`RuntimeApi`）。テクスチャの作成は呼ばない |

この試験は `#[ignore]` 付きで、device の無い環境では数えるだけ。

### 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ enabled_features
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,test-support --test backend_vulkan_texture_format_query
```

device の試験のファイルは、どちらの feature の組でも `0 passed; 0 failed; 8 ignored` と数えられる。

## 完了の条件の確かめ（BC 系）

記録の正は private spec 側にある（TASK-1326。ポインタのみ）。

時点のコミット: `50fba4d5`

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 表の BC 系 14 鍵の行 | 下の `grep -c`（表の全体は `grep -cE '^    (bc_)?row!\(' …`） | `14`（表の全体は `57`） |
| 2 | device に触らない単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ enabled_features` | `40 passed; 0 failed; 0 ignored` |
| 3 | 14 鍵の device の要る試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query`・`--features backend-vulkan,graphics,test-support` の同じ試験 | どちらも `0 passed; 0 failed; 8 ignored` |
| 4 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count` | `1 passed; 0 failed` |
| 5 | 依存の差と `deps-approved.toml` | `git diff --stat 511bc022^ 50fba4d5 -- Cargo.lock deps-approved.toml Cargo.toml`・`make deps-check` | 差は空・終了コード 0 |
| 6 | 2/4 の試験を含む main の push の CI | `gh run view 48745941146 --json conclusion,headSha,event,headBranch`・`git merge-base --is-ancestor de398c2e <headSha>` | `success`・headSha `de398c2e7fc9f25cd99b9e1a8ff6b58c35558f7f`・event `push`・headBranch `main`・祖先の確かめは終了コード 0 |

device の要る試験は `--ignored` を付けずに流したので、`ignored` と数えられるだけで走っていない。`test result:` の `passed` は走って通った本数、`ignored` は走っていない本数を表す。

```text
$ grep -c 'bc_row!(TEXFORMAT_BC' crates/contract/src/backend_vulkan/format_query.rs
14
$ grep -cE '^    (bc_)?row!\(' crates/contract/src/backend_vulkan/format_query.rs
57
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
8
$ gh run view 48745941146 --json conclusion,headSha,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"de398c2e7fc9f25cd99b9e1a8ff6b58c35558f7f"}
```

## ETC2・EAC 10 形式と ASTC の LDR 28 鍵の行と機能の有効化（TASK-1327 の 2/6）

ETC2・EAC の 10 鍵（`texformat:Etc2Rgb8Unorm`・`Etc2Rgb8UnormSrgb`・`Etc2Rgb8A1Unorm`・`Etc2Rgb8A1UnormSrgb`・`Etc2Rgba8Unorm`・`Etc2Rgba8UnormSrgb`・`EacR11Unorm`・`EacR11Snorm`・`EacRg11Unorm`・`EacRg11Snorm`）と、ASTC の 14 ブロックそれぞれの `Unorm`・`UnormSrgb` の 28 鍵（`texformat:Astc.B4x4.Unorm` から `Astc.B12x12.UnormSrgb`）の行を、別の表 `TEXTURE_FORMAT_TABLE` に足した。

### 値の決め方

値は物理 device の機能だけで決め、形式特性は読まない。機能の値は `open_device` が既に呼ぶ `vkGetPhysicalDeviceFeatures` の結果から取るので、下位の呼び出しは増えない。

| 鍵 | 読む機能 |
| -- | -------- |
| ETC2 の 6 鍵・EAC の 4 鍵 | `textureCompressionETC2` |
| ASTC の `Unorm`・`UnormSrgb` の 28 鍵 | `textureCompressionASTC_LDR` |

| 状態 | 水準 | 理由 | 根拠 |
| ---- | ---- | ---- | ---- |
| 捕捉が無い | `S0` | なし | なし |
| 機能が真 | `S2` | なし | `RuntimeApi` |
| 機能が偽 | `Unsupported` | `NotSupported` | `RuntimeApi` |

同じ機能に結んだ鍵は、同じ捕捉から同じ値を返す。

### 部品

| 部品 | 役割 |
| ---- | ---- |
| `CompressionFeatures`（欄 `etc2`・`astc_ldr`） | `bc` に並ぶ機能の真偽 |
| `CompressionKind`（`Etc2`・`AstcLdr`） | 行が読む機能の種類 |
| `compression_features_of` | 3 つの機能の真偽を物理 device の機能の組から写す |

### 機能の有効化

`EnabledFeatures`・`enabled_features`・`to_vk_features` は、物理 device が `textureCompressionETC2`・`textureCompressionASTC_LDR` に対応するときだけ、それぞれの機能を立てて `create_device` に渡す。立てる欄は物理 device が対応すると答えた欄の部分集合で、`create_device` の `// SAFETY:` の列挙を 4 欄に直した。unsafe の個数は変わらない。

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `etc2_and_eac_rows_are_the_ten_keys` | 規則が `Etc2` の行の鍵が 10 鍵と一致し、鍵の一覧にある |
| `astc_ldr_rows_are_the_twenty_eight_keys` | 規則が `AstcLdr` の行の鍵が 28 鍵と一致し、`Hdr` の鍵の行は規則 `AstcHdr` で、`AstcLdr` の行に混ざらない |
| `etc2_and_astc_ldr_values_follow_their_own_feature` | 3 つの機能の 8 通りで、各鍵が自分の機能だけに従い、捕捉なしで `S0` |
| `compression_features_follow_the_physical_feature` | 3 つの機能が独立に写る |
| `capability_of_returns_etc2_and_astc_ldr_values_from_their_features` | `vulkan_capability_of` 越しの 38 鍵の値 |
| `enabled_features_follow_etc2_and_astc_ldr_support` | 2 機能の対応 4 通りでの有効化と、ほかの欄を立てないこと |

直した試験: `table_keys_are_the_listed_formats`（行数と鍵の集合に `Hdr` の 14 鍵を含む）・`bc_rows_do_not_add_format_properties_reads`（規則が `Bc` の行に絞った）・`capability_of_returns_the_bc_values_from_the_compression_feature`（同）・`enabled_features_cover_the_four_support_combinations`（ETC2・ASTC の LDR の欄が物理 device の値で立つ）。

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ enabled_features
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

## ASTC の Hdr 14 鍵の行と機能の有効化（TASK-1327 の 3/6）

ASTC の 14 ブロックそれぞれの `Hdr` の 14 鍵（`texformat:Astc.B4x4.Hdr` から `Astc.B12x12.Hdr`）の行を、別の表 `TEXTURE_FORMAT_TABLE` に足した。

### 値の決め方

値は物理 device の機能 `textureCompressionASTC_HDR` だけで決め、14 鍵は同じ捕捉から同じ値を返す。

| 状態 | 水準 | 理由 | 根拠 |
| ---- | ---- | ---- | ---- |
| 捕捉が成り立たない（実効の版が 1.1 未満）・`compression` の捕捉が無い | `S0` | なし | なし |
| 機能が真 | `S2` | なし | `RuntimeApi` |
| 機能が偽 | `Unsupported` | `NotSupported` | `RuntimeApi` |

### 捕捉

`format_query::capture_astc_hdr` が、実効の版と 2 つの閉包から `AstcHdrCapture`（欄 `supported`・`needs_extension`）を作る。

| 実効の版 | 動き |
| -------- | ---- |
| 1.1 未満（variant が 0 以外を含む） | どちらの閉包も呼ばず `supported` は `None` |
| 1.3 以上 | 拡張の一覧を取らず、機能の読みの閉包を 1 回呼ぶ。`needs_extension` は偽 |
| 1.1 以上 1.3 未満 | 拡張 `VK_EXT_texture_compression_astc_hdr` が一覧にあるときだけ機能を読む。無ければ偽。機能が真なら `needs_extension` が真。一覧の取得の失敗は `vk_failure` で写した `Err` |

結果は `CompressionFeatures` の欄 `astc_hdr`（`Option<bool>`）に入り、`CompressionKind::AstcHdr` の行が読む。

### 下位の呼び出しの置き場

物理 device の拡張の一覧の取得と `vkGetPhysicalDeviceFeatures2` の鎖の読みは、`backend_vulkan/physical_features.rs` の関数 `device_extensions`・`read_features2` に 1 か所ずつまとめた。`open_device` の timeline semaphore の読み・`shader_arith` の読み・この捕捉の読みは、どれも読む範囲 `Features2Plan` を渡してこの関数を呼ぶ。拡張名の完全一致の判定は `has_extension`。

### 機能の有効化

`open_device` は、`textureCompressionASTC_HDR` が真と読めた device でだけ、`VkPhysicalDeviceTextureCompressionASTCHDRFeatures` を `create_device` の `pNext` につなぐ。版が 1.3 未満のときは、拡張名を有効にする拡張の列（`device_extension_names`）に入れる。拡張の列は float の atomic の加算の拡張と合わせて局所の 1 本にし、組み立ては `device_extension_names` の 1 か所だけで行う（`shader_arith` の作成の鎖は拡張名を設定しない）。ASTC の HDR の拡張は Vulkan 1.3 でコアに入ったので、門は 1.3 以上で、1.3 未満は拡張の一覧で確かめる。`create_device` の `// SAFETY:` の文はこの組に合わせて直した。

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `astc_hdr_rows_are_the_fourteen_keys` | 規則が `AstcHdr` の行の鍵が 14 鍵と一致し、鍵の一覧にある |
| `astc_hdr_values_follow_the_capture` | 真・偽・捕捉なしで 14 鍵が同じ値を返し、ほかの圧縮形式の鍵は影響を受けない |
| `astc_hdr_capture_follows_the_version_gates` | 版ごとの閉包の呼ばれ方と `supported`・`needs_extension` |
| `astc_hdr_capture_propagates_the_list_failure` | 一覧の取得の失敗が `Err` で伝わり、機能を読まない |
| `etc2_and_astc_ldr_values_follow_their_own_feature` | 4 つの機能の 16 通りで、各鍵が自分の機能だけに従う |
| `extension_lookup_is_exact` | 拡張名の完全一致と、NUL で終わらない名前を無いものとして扱うこと |

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query physical_features
cargo test -p fandhe-silicon-contract --features backend-vulkan,vulkan-shader-arith,fault-injection,test-support --lib -- shader_arith
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

## ETC2・EAC・ASTC の値の試験（TASK-1327 の 4/6）

ETC2・EAC 10 鍵と ASTC 42 鍵（LDR 28・Hdr 14）の値を、device に触らない単体試験と、公開の口だけを呼ぶ device の要る試験で確かめる。

### device に触らない試験

| 試験 | 確かめる内容 |
| ---- | ------------ |
| `etc2_and_eac_keys_are_the_ten_constants` | 10 形式と core の鍵の組が一致し、表に 1 行ずつで規則が `Etc2` |
| `astc_keys_are_the_forty_two_core_constants_split_by_channel` | 42 鍵の集合が LDR 28 と Hdr 14 の和で重ならず、各組が 1 回ずつ現れ、channel と規則が対応する |
| `astc_hdr_values_match_the_astc_hdr_field_in_every_state` | Hdr の 14 鍵の値が欄 `astc_hdr` だけで決まる |
| `version_gates_reach_the_hdr_values` | 版の門と拡張の有無から取り出した捕捉を通しで当て、Hdr は門に、ETC2・LDR は物理 device の機能に従う |
| `etc2_eac_astc_keys_pass_the_common_table_checks` | 52 行が `check_table_keys`・`check_table_queries` を圧縮の状態の全組で通る |
| `existing_rows_keep_their_values_for_every_etc2_and_astc_state` | 形式特性の 43 行・BC・行の無い鍵の値が圧縮の状態で変わらない |
| `capability_of_returns_astc_hdr_values_from_the_capture` | `vulkan_capability_of` 越しの Hdr の行の値 |
| `hdr_extension_is_named_only_when_the_capture_needs_it` | 拡張名は捕捉が拡張を要るときだけ拡張の列に入る |
| `enabled_features_follow_each_compression_field_independently` | 有効にする機能の欄が物理 device の同じ欄だけに従う |

### device の要る試験

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `etc2_eac_astc_format_keys_answer_one_value_per_feature`（`tests/backend_vulkan_texture_format_query.rs`） | `query`・`query_ex`・共通の枠の検査 | 52 鍵を機能ごとの 3 組に分け、組ごとに 1 つの値。ETC2・LDR は `S2` か `Unsupported`、Hdr は `S0` も加えた 3 通り。値は標準出力に出す |

`#[ignore = "requires a Vulkan device"]` を付けてあり、device の無い環境では数えるだけで走らせない。テクスチャの作成は呼ばない。

確かめ方:

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ enabled_features device_extension_names hdr_extension
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib -- format_query
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,test-support --test backend_vulkan_texture_format_query
```

device の試験のファイルは、どちらの feature の組でも `0 passed; 0 failed; 9 ignored` と数えられる。

## 完了の条件の確かめ（ETC2・EAC・ASTC）

記録の正は private spec 側にある（TASK-1327。ポインタのみ）。

時点のコミット: `51e7684e`

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 表の ETC2・EAC 10 鍵・ASTC の LDR 28 鍵・Hdr 14 鍵の行（合わせて 52） | 下の `grep -c`（表の全体は `grep -cE '^    ([a-z0-9_]+_)?row!\(' …`） | `10`・`28`・`14`（表の全体は `109`） |
| 2 | device に触らない単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib -- format_query capability_of_ enabled_features device_extension_names hdr_extension` | `59 passed; 0 failed; 0 ignored` |
| 3 | 同じ試験の `backend-vulkan` だけの組と、物理 device の機能の読み出しの試験 | `--features backend-vulkan --lib -- format_query`・`--features backend-vulkan,test-support --lib -- physical_features` | `41 passed; 0 failed`・`1 passed; 0 failed` |
| 4 | 52 鍵の device の要る試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query`・`--features backend-vulkan,graphics,test-support` の同じ試験 | どちらも `0 passed; 0 failed; 9 ignored` |
| 5 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count` | `1 passed; 0 failed` |
| 6 | 依存の差と `deps-approved.toml` | `git diff --stat d7df3207^ 51e7684e -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml`・`make deps-check` | 差は空・終了コード 0 |
| 7 | 4/6 の試験を含む main の push の CI | `gh run view 48772303586 --json conclusion,headSha,event,headBranch`・`git merge-base --is-ancestor 51e7684e <headSha>` | `success`・headSha `51e7684edff517b16c96d69298eda1d65caf2d67`・event `push`・headBranch `main`・祖先の確かめは終了コード 0 |

device の要る試験は `--ignored` を付けずに流したので、`ignored` と数えられるだけで走っていない。`test result:` の `passed` は走って通った本数、`ignored` は走っていない本数を表す。

```text
$ grep -c 'etc2_row!(TEXFORMAT_' crates/contract/src/backend_vulkan/format_query.rs
10
$ grep -c 'astc_ldr_row!(TEXFORMAT_ASTC' crates/contract/src/backend_vulkan/format_query.rs
28
$ grep -c 'astc_hdr_row!(TEXFORMAT_ASTC' crates/contract/src/backend_vulkan/format_query.rs
14
$ grep -cE '^    ([a-z0-9_]+_)?row!\(' crates/contract/src/backend_vulkan/format_query.rs
109
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_texture_format_query 2>&1 | grep -oE '^test [a-z0-9_:]+ \.\.\. ignored' | wc -l
9
$ gh run view 48772303586 --json conclusion,headSha,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"51e7684edff517b16c96d69298eda1d65caf2d67"}
```
