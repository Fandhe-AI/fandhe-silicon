# macOS 向けのビルドの Vulkan の背後実装（TASK-1514）

macOS 向けのビルドに Vulkan の背後実装がどう含まれるかと、macOS 向けの lint の組についての、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 今の条件

| 対象 | 条件 | 確かめ方 |
| ---- | ---- | -------- |
| module `backend_vulkan` | feature `backend-vulkan` かつ wasm32 でない。Apple の target（`target_vendor = "apple"`）では feature `backend-vulkan-portability` も要る | `grep -n -B3 "pub mod backend_vulkan;" crates/contract/src/lib.rs` |
| `enabled_backends()` が Vulkan を数える | 同じ | `sed -n '/fn enabled_backends/,/^}/p' crates/contract/src/build_backends.rs` |

`backend-vulkan-portability` は `backend-vulkan` を有効にするだけで、依存を足さない。`default` には入らない。
Apple の target で `backend-vulkan` だけを有効にすると、module を含めずにビルドが通り、`BackendKind::Vulkan` の要求は含まれない背後実装の要求と同じく `InvalidCombination` になる。
この組でも依存 `ash` は依存グラフに残るので、`lib.rs` の `use ash as _;` で cargo の使わない依存の警告を防ぐ。

## 組ごとの含まれ方

| 有効な feature | Apple の target | ほかの target（wasm32 以外） | wasm32 |
| -------------- | --------------- | ---------------------------- | ------ |
| `backend-vulkan`（`backend-vulkan-portability` なし） | 含まれない | 含まれる | 含まれない |
| `backend-vulkan-portability` | 含まれる | 含まれる | 含まれない |
| `--all-features` | 含まれる | 含まれる | 含まれない |
| どちらもなし | 含まれない | 含まれない | 含まれない |

macOS で Vulkan の試験を流すときは、コマンドの feature に `backend-vulkan-portability` を足す。付けないと、Vulkan の試験は組み立てられず 0 件になる。

## 条件の抜けを見る試験

`crates/contract/tests/vulkan_apple_gate_source.rs` は `crates/contract` の `src/` と `tests/` の下（下位のディレクトリを含む）のソースの文字列を読み、どの feature の組でも流れる。

Vulkan の試験を足すときは、次のどちらかを置く。

- Vulkan だけの試験のファイル: `#![cfg(...)]` の上に `#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]` の 1 行
- ほかの背後実装の試験も持つファイル: `feature = "backend-vulkan"` の項を、すべて `all(feature = "backend-vulkan", any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))` に置き換える

## feature の範囲と実行の組を見る試験

`crates/contract/tests/feature_default_scope.rs` は、`backend-vulkan-portability` について次を確かめる。

- 中身が `["backend-vulkan"]` と完全に一致する（依存を足さない）
- `default` と本番の 4 組から届かない
- 足した組がテスト・診断専用の feature に届かない
- `scripts/build-profiles.sh` の `NATIVE_SETS` と `WASM_SETS` に組が 1 行ずつある

| 区画 | 組 |
| ---- | -- |
| `NATIVE_SETS` | `backend-vulkan-portability` |
| `WASM_SETS` | `contract-core,cpu-isa,cpu-ops,backend-vulkan-portability` |

## feature を足す前の含まれ方（記録）

`backend-vulkan-portability` を足す前は、macOS で `backend-vulkan` だけを有効にすると、module `backend_vulkan` が見え、`enabled_backends()` に Vulkan が入った。今の条件は上の表。

CI の run `53158818509`（commit `b363717b`）の job `make verify + build-profiles (macos-latest)` は、次のコマンドを流している。

```bash
cargo test -p fandhe-silicon-contract --no-default-features --features backend-vulkan
```

この組で、次の試験がログに `ok` で出ている。

| 試験 | 場所 |
| ---- | ---- |
| `backend_vulkan_module_is_visible` | `crates/contract/tests/backend_cfg_gate.rs` |
| `vulkan_build_counts_vulkan` | `crates/contract/tests/build_backends.rs` |
| `enabled_backends_match_the_features_and_target` | `crates/contract/tests/build_backends.rs` |

対照として、同じ run の job `hook script tests (macos-latest)` では、`backend-vulkan` を含まない組（`--no-default-features --features backend-metal`）で `crates/contract/tests/build_backends.rs` の `non_vulkan_build_omits_vulkan` が `ok` で出ている。

## macOS 向けの lint

`make darwin-clippy`（`scripts/darwin-clippy.sh`）は、`aarch64-apple-darwin` 向けの clippy（`--all-targets`、`-D warnings`）を次の 5 回流す。型検査だけで、リンクも実行もしない。

| # | 対象 | feature の指定 |
| - | ---- | -------------- |
| 1 | workspace | `--all-features` |
| 2 | 契約の crate | `--features backend-metal`（既定の feature 付き） |
| 3 | 契約の crate | 名前を並べた組（既定の feature なし。feature を足しても自動では入らない） |
| 4 | 契約の crate | `contract-core,cpu-isa,cpu-ops,backend-vulkan,backend-cuda,graphics,ext-interop`（既定の feature なし） |
| 5 | 契約の crate | `backend-vulkan,hot-reload`（既定の feature なし） |

3 の組の中身は、`scripts/darwin-clippy.sh` の `CONTRACT_SETS` の 1 つ目。

3〜5 の組は `backend-vulkan-portability` を含まないので、module `backend_vulkan` が無い形を見る。module が入る形は 1 の `--all-features` が見る。
