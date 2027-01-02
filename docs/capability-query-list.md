# 能力の一覧の問合せと Metal の背後実装の一覧・形式単位・表示先の鍵・上限（TASK-179）の所在と本リポの現状

TASK-179 の作業のうち、共通の crate の鍵の一覧の識別と一覧の問合せの所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。書式は [metal-capability-query](metal-capability-query.md)（TASK-173）に合わせる。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-179。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 一覧の識別 | `fandhe_silicon_core::capability::KeyList`（4 値・`keys`） | `grep -n 'enum KeyList\|pub fn keys' crates/core/src/capability.rs` |
| 一覧の問合せ | `Capabilities::query_list`（既定の実装つき） | `grep -n 'fn query_list' crates/core/src/capability.rs` |
| 表示先の鍵 | `fandhe_silicon_core::feature_key::FEATURE_SURFACE` | `grep -n 'FEATURE_SURFACE' crates/core/src/feature_key.rs` |
| 試験 | `crates/core/tests/capability_query_list.rs`。device に触らない | `cargo test -p fandhe-silicon-core --all-features --test capability_query_list` |
| cfg | 条件なし。故障の差し込みの包み越しの試験は feature `fault-injection` の裏 | `crates/core/tests/capability_query_list.rs` |

## 鍵の一覧の識別と一覧の問合せ（1/4）

`KeyList` は 4 値で、`keys` が指す一覧と鍵の数は次のとおり。

| 値 | 一覧 | 鍵の数 |
| -- | ---- | ------ |
| `Features` | `FEATURE_QUERY_KEYS` | 79 |
| `Downlevel` | `DOWNLEVEL_QUERY_KEYS` | 26 |
| `Limits` | `LIMIT_QUERY_KEYS` | 57 |
| `TextureFormats` | `TEXTURE_FORMAT_QUERY_KEYS` | 118 |

`Capabilities::query_list(list)` は、`list.keys()` の順に `(鍵, query_ex の値)` の組を返す。

- 既定の実装は一覧の鍵ごとに `query_ex` を 1 回ずつ呼ぶ。返す組の数は一覧の長さと同じ
- `S0` の鍵と `Unsupported` の鍵も組に含める
- `dyn Capabilities` からも呼べる
- `FaultInjecting` で包んだ値は上書きしないので、各組は包みの `query_ex` の値と一致する

`FEATURE_SURFACE`（`feature:SURFACE`）は 4 つの一覧のどれにも含めない。`FEATURE_QUERY_KEYS` は 79 件のまま。

確かめ方:

```text
cargo test -p fandhe-silicon-core --all-features --test capability_query_list
```

`test result:` の行が 5 passed になる。`--all-features` を付けないと故障の差し込みの包み越しの 1 本が外れ、4 passed になる。
`KeyList::keys` の doctest は `cargo test -p fandhe-silicon-core --doc capability` で流れる。

## Metal の表示先の鍵の行（2/4）

`metal_capability_of` は `feature:SURFACE`（`FEATURE_SURFACE`）に、どの捕捉の値でも次の値を返す。`MetalDevice` の `query`・`query_ex` はこの関数を呼ぶ。

| 項目 | 値 |
| ---- | -- |
| 段 | `Unsupported` |
| 理由 | `Some(UnsupportedReason::NotSupported)` |
| 根拠 | `None` |

- 捕捉の失敗・Apple の family なし・family 1・6・9 のどれでも同じ値になる
- 値は 8 行の表 `METAL_FEATURE_TABLE` とは別の 1 行の表 `METAL_SURFACE_TABLE` が返す。`metal_capability_of` は 8 行の表に行があればその表を、なければ 1 行の表を引く
- 8 行の表の行と `FEATURE_QUERY_KEYS` の 79 鍵の値は変わらない。どちらの表にも無い鍵は `UNLISTED_FEATURE_QUERY` を返す

確かめ方:

```text
cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::capability_tests
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::capability_tests
```

`test result:` の行は、1 本目が 8 passed、2 本目が 6 passed になる（共通の規則の検査 2 本は feature `test-support` の裏）。

## device の要る試験（3/4）

`crates/contract/tests/backend_metal_capability_list.rs`（`required-features` は `backend-metal` と `test-support`。`#![cfg(target_os = "macos")]`）に置く。
どの試験も `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付きで、既定では流れない。

| 試験 | 確かめること |
| ---- | ------------ |
| `query_list_matches_query_ex_for_every_list` | `KeyList` の 4 値それぞれで、`query_list` の長さと各要素の鍵が `keys` と同じ並びで、各要素の値が `query_ex` と等しく、`check_query_ex` が通り、段階が `S0` の鍵が 0 件。`list:` の行（鍵の数・`S0` の数・`Unsupported` の数）を標準出力に出す |
| `texture_format_unit_matches_the_format_key` | `TextureFormat::all()` と `TEXTURE_FORMAT_QUERY_KEYS` の長さが等しく、同じ位置の組ごとに `texture_format_features(format).format_query()` が `query_ex(key)` と等しい |
| `surface_key_is_not_supported_on_a_requested_device` | `ComputeOnly`（feature `graphics` があれば `Graphics` も）の device で、`FEATURE_SURFACE` が `Unsupported`・`NotSupported`・根拠なし。`query` の段階が `Unsupported`。`surface:` の行を標準出力に出す |
| `limits_match_the_native_values_and_print_them` | `limits()` の `max_buffer_bytes` が Metal の `maxBufferLength` と等しく、`max_dispatch_dims` が `[u32::MAX; 3]`、`max_texture_size` が 16384。`limits:` の行を標準出力に出す |

確かめ方（device を使わない。macOS 以外では 0 件）: `cargo test -p fandhe-silicon-contract --all-features --test backend_metal_capability_list`

```text
running 0 tests
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-179。ポインタのみ）。

時点のコミット: `f0c9b16c`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 共通の crate の公開テスト | `cargo test -p fandhe-silicon-core --all-features --test capability_query_list` | 下の (1) の行、終了コード 0 |
| 2 | 単体の試験（`--all-features`） | `cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::capability_tests` | 下の (2) の行、終了コード 0 |
| 3 | 単体の試験（`backend-metal` だけ） | `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::capability_tests` | 下の (3) の行、終了コード 0 |
| 4 | device の要る試験のファイル | `cargo test -p fandhe-silicon-contract --all-features --test backend_metal_capability_list` | 下の (4) の行、終了コード 0 |
| 5 | macOS の型検査 | `cargo clippy --target aarch64-apple-darwin -p fandhe-silicon-contract --all-targets --features backend-metal -- -D warnings`、同じコマンドの `--features backend-metal,test-support`、`--features backend-metal,test-support,graphics`、`--all-features` | 4 つとも終了コード 0 |
| 6 | device の要る試験の本数 | `grep -cE '^\s*#\[ignore' crates/contract/src/backend_metal.rs`、`grep -cE '^\s*#\[ignore' crates/contract/tests/backend_metal_capability_list.rs` | 下の表 |
| 7 | 依存 | `make deps-check`、`git diff --stat 3a84eed HEAD -- Cargo.lock deps-approved.toml` | `make deps-check` は終了コード 0。差分は 0 行 |
| 8 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count` | 下の (8) の行、終了コード 0 |
| 9 | 公開 API の検査 | `make public-api-check`、`make public-name-check`、`make public-api-webgpu-check`、`make public-api-sdk-check` | 4 つとも終了コード 0 |

(1)

```text
running 5 tests
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(2)

```text
running 8 tests
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 377 filtered out; finished in 0.00s
```

(3)

```text
running 6 tests
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 167 filtered out; finished in 0.00s
```

(4)

```text
running 0 tests
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(8)

```text
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s
```

(6) の行頭の `#[ignore` の数:

| ファイル | 数 |
| -------- | -- |
| `crates/contract/src/backend_metal.rs` | 98 |
| `crates/contract/tests/backend_metal_capability_list.rs` | 4 |

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | 鍵の一覧の識別と一覧の問合せ | #3788 |
| 2/4 | Metal の表示先の鍵の行 | #3789 |
| 3/4 | device の要る試験 | #3790 |
| 4/4 | 完了の条件の確かめ | #3791 |

## 今の値の補い（base ebafd36d）

「Metal の表示先の鍵の行（2/4）」の「8 行の表」`METAL_FEATURE_TABLE` は 11 行になった（Vulkan 専用の機能の 3 行を足した。TASK-1226。[metal-vulkan-only-feature-query](metal-vulkan-only-feature-query.md)）。`FEATURE_QUERY_KEYS` の鍵のうち値が変わったのはその頁の 4 つの鍵だけ（`FEATURE_VULKAN_EXTERNAL_MEMORY_FD` は根拠だけ、足した 3 行の鍵は理由が `UnknownFeature` から `NoApi`）で、`feature:SURFACE` の値と、表を引く順は変わらない。

## 今の値の補い（base ac9dec9b）

「Metal の表示先の鍵の行（2/4）」の「8 行の表」`METAL_FEATURE_TABLE` は 13 行になった（上の補いの 11 行に、ポリゴンの点の塗りと保守的ラスタライズの 2 行を足した。TASK-1190。[metal-raster-feature-query](metal-raster-feature-query.md)）。`FEATURE_QUERY_KEYS` の鍵のうち、この 2 行で値が変わったのは `FEATURE_POLYGON_MODE_POINT`・`FEATURE_CONSERVATIVE_RASTERIZATION` の 2 つだけで、理由が `UnknownFeature` から `NoApi` に変わった（段階は `Unsupported`、根拠なしのまま）。`feature:SURFACE` の値と、表を引く順は変わらない。

## 今の値の補い（base f43f41b6）

「Metal の表示先の鍵の行（2/4）」の「8 行の表」`METAL_FEATURE_TABLE` は 14 行になった（上の補いの 13 行に、`FEATURE_POLYGON_MODE_LINE` の 1 行を足した。TASK-1189。[metal-polygon-line-query](metal-polygon-line-query.md)）。`FEATURE_QUERY_KEYS` の鍵のうち、この行で値が変わったのは `FEATURE_POLYGON_MODE_LINE` だけで、`Unsupported`・`UnknownFeature` から `S1`・理由なし・根拠 `StaticVendorTable` に変わった。`feature:SURFACE` の値と、表を引く順は変わらない。

## 今の値の補い（base c11c5493）

`METAL_FEATURE_TABLE` は 14 行のまま。別の表 `METAL_COMPUTE_EXTENSION_TABLE`（16 行・規則はどれも `MetalRule::NoApi`。TASK-2051）が加わり、表を引く順は、機能の表・形式の鍵の表・`METAL_COMPUTE_EXTENSION_TABLE`・`METAL_SURFACE_TABLE` になった。

## 今の値の補い（base 03ae1ba9）

「Metal の表示先の鍵の行（2/4）」の「8 行の表」`METAL_FEATURE_TABLE` は 15 行になった（上の補いの 14 行に、`FEATURE_TEXTURE_ATOMIC` の 1 行を足した。TASK-1951。[metal-texture-atomic](metal-texture-atomic.md)）。`FEATURE_QUERY_KEYS` の鍵のうち、この行で値が変わったのは `FEATURE_TEXTURE_ATOMIC` だけで、`Unsupported`・`UnknownFeature` から、捕捉した値で決まる値に変わった。`feature:SURFACE` の値と、表を引く順は変わらない（行数は `grep -n 'static METAL_FEATURE_TABLE' crates/contract/src/backend_metal.rs`、値は `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::msl_version_tests` で確かめた）。

## 今の値の補い（base 3ce692b5）

`METAL_FEATURE_TABLE` は 16 行になった（`SHADER_LOG` の 1 行を足した。TASK-1567。[shader-log-capability](shader-log-capability.md)）。`FEATURE_QUERY_KEYS` の鍵の値と、表を引く順は変わらない。

## 今の値の補い（TASK-1166）

`METAL_FEATURE_TABLE` は 17 行になった（`FEATURE_SHADER_EARLY_DEPTH_TEST` の 1 行を足した。TASK-1166）。`FEATURE_QUERY_KEYS` の鍵のうち、この行で値が変わったのは `FEATURE_SHADER_EARLY_DEPTH_TEST` だけで、`Unsupported`・`UnknownFeature` から `S1`・理由なし・根拠 `StaticVendorTable` に変わった。`feature:SURFACE` の値と、表を引く順は変わらない（行数は `grep -n 'static METAL_FEATURE_TABLE' crates/contract/src/backend_metal.rs`、値は `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::shader_misc_feature_tests` で確かめた）。

`METAL_FEATURE_TABLE` は 18 行になった（上の 17 行に、`FEATURE_SHADER_BARYCENTRICS` の 1 行を足した。TASK-1166）。`FEATURE_QUERY_KEYS` の鍵のうち、この行で値が変わったのは `FEATURE_SHADER_BARYCENTRICS` だけで、`Unsupported`・`UnknownFeature` から、捕捉した値で決まる値に変わった。`feature:SURFACE` の値と、表を引く順は変わらない（行数は `grep -n 'static METAL_FEATURE_TABLE' crates/contract/src/backend_metal.rs`、値は `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::shader_misc_feature_tests` で確かめた）。

`METAL_FEATURE_TABLE` は 19 行になった（上の 18 行に、`FEATURE_SHADER_PER_VERTEX` の 1 行を足した。TASK-1166）。`FEATURE_QUERY_KEYS` の鍵のうち、この行で値が変わったのは `FEATURE_SHADER_PER_VERTEX` だけで、`Unsupported`・`UnknownFeature` から、捕捉した値で決まる値に変わった。`feature:SURFACE` の値と、表を引く順は変わらない（行数は `grep -n 'static METAL_FEATURE_TABLE' crates/contract/src/backend_metal.rs`、値は `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::shader_misc_feature_tests` で確かめた）。

## 今の値の補い（TASK-2061）

Vulkan の compute の拡張の鍵は、能力の表・表示先の表とは別の表 `VULKAN_COMPUTE_EXTENSION_TABLE` で答える（TASK-2061。[vulkan-compute-extension-capability](vulkan-compute-extension-capability.md)）。`FEATURE_QUERY_KEYS` の鍵の値は変わらない。
