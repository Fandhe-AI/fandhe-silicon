# macOS 向けのビルドの Vulkan の背後実装（TASK-1514）

macOS 向けのビルドに Vulkan の背後実装がどう含まれるかと、macOS 向けの lint の組についての、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 今の条件

| 対象 | 条件 | 確かめ方 |
| ---- | ---- | -------- |
| module `backend_vulkan` | feature `backend-vulkan` かつ wasm32 でない | `grep -n -B2 "pub mod backend_vulkan;" crates/contract/src/lib.rs` |
| `enabled_backends()` が Vulkan を数える | 同じ | `grep -n -A1 'feature = "backend-vulkan"' crates/contract/src/build_backends.rs` |

## macOS で `backend-vulkan` だけを有効にしたとき

module `backend_vulkan` が見え、`enabled_backends()` に Vulkan が入る。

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
