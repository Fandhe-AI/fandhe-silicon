# 背後実装の集合とビルドが持つ背後実装の問合せ（TASK-139）の所在と本リポの現状

TASK-139 の作業を進めるにあたり、記録の所在と本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-139。ポインタのみ）。内容・理由・経緯は本書に置かない。
`docs/spec` は submodule（`update = none`）で、指している版は `git ls-tree origin/main docs/spec` で確かめる。

## 本リポの現状

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `BackendKind` | `crates/core/src/capability.rs` にある。`#[non_exhaustive]`。値は `Metal`・`Vulkan`・`Cuda`・`Dx12Compute`・`Gl`（GL と GLES）の 5 つで、この順に宣言されている | `grep -n 'pub enum BackendKind' -A 10 crates/core/src/capability.rs` |
| `DeviceRequest` | `crates/core/src/device.rs` にある。フィールドは `backend`・`profile`・`ownership` の 3 つ | `grep -n 'pub struct DeviceRequest' -A 8 crates/core/src/device.rs` |
| `ContractError::InvalidCombination` | `crates/core/src/error.rs` にある。`String` を 1 つ持つ | `grep -n 'InvalidCombination' crates/core/src/error.rs` |
| 背後実装の種類の不一致の照らし | 3 つの背後実装の `request` が、device を作る前に `DeviceRequest` の `backend` を自分の種類と比べ、違えば `InvalidCombination` を返す。置き場は Metal が `backend_metal.rs` の `request_build` の先頭、Vulkan・CUDA が `backend_vulkan.rs`・`backend_cuda.rs` の `check_request` の先頭。3 か所とも、この照らしの直後に `check_backend_in_build` を呼び、`enabled_backends()` に無い背後実装の要求を `InvalidCombination` で拒む | `grep -n 'cannot serve backend' crates/contract/src/backend_*.rs`。`grep -n 'check_backend_in_build' crates/contract/src/backend_*.rs`（3 件） |
| `request` の呼び出しの数 | 各 module に `request_call_count` がある。feature `fault-injection` の裏にある。Metal は `cfg(target_os = "macos")` の module `imp` の中にある | `grep -n 'fn request_call_count' -B 1 crates/contract/src/backend_*.rs` |
| 背後実装の module の条件 | 下の表のとおり（`crates/contract/src/lib.rs`） | `grep -n 'backend_' -B 3 crates/contract/src/lib.rs` |
| target ごとの依存の宣言 | objc2 系の 4 件は `cfg(target_os = "macos")` の下、`ash`・`cudarc`・`libloading` は `cfg(not(target_arch = "wasm32"))` の下にある | `grep -n "^\[target" -A 4 crates/contract/Cargo.toml` |
| 集合の型と問合せの関数 | 集合の型 `BackendSet` は `crates/core/src/backend_set.rs` にあり、`lib.rs` が条件なしで `pub mod backend_set` を置く。要素の定数 `METAL`・`VULKAN`・`CUDA`・`DX12_COMPUTE`・`GL` の bit は `BackendKind` の宣言の順に 1・2・4・8・16。同じ module に、集合の演算 5 つ（`complement`・`difference`・`intersection`・`symmetric_difference`・`union`）、その場で変える口 4 つ（`insert`・`remove`・`set`・`toggle`）、列挙 2 つ（`iter`・`iter_names`）がある。`complement` は未知の bit を落とし、`difference` は `other` の未知の bit も落とし、ほかの演算は未知の bit を bit の演算のまま保つ。`iter` は宣言の順に 1 要素ずつ返して未知の bit を末尾に 1 つの値でまとめ、`iter_names` は名前のある要素だけを返す。ビルドが持つ背後実装は、契約の crate の `crates/contract/src/build_backends.rs` の `enabled_backends`（引数なしの `const fn`）が返す。`lib.rs` は `#[cfg(feature = "contract-core")] pub mod build_backends` を置く | `grep -n 'pub struct BackendSet' crates/core/src/backend_set.rs`（1 件）。`grep -n 'pub const fn enabled_backends' crates/contract/src/build_backends.rs`（1 件）。`cargo test -p fandhe-silicon-contract build_backends`。`git grep -n -e bitflags -- crates`（0 件）。`grep -n -e 'pub const fn complement' -e 'pub fn iter' crates/core/src/backend_set.rs`（3 件）。`cargo test -p fandhe-silicon-core backend_set` |
| 集合の行の試験 | 外の crate からの試験が `crates/core/tests/backend_set_rows.rs` にある。`all`・`bits`・`empty`・`from_bits`・`from_bits_retain`・`from_bits_truncate`・`contains`・`intersects`・`is_all`・`is_empty`・`from_name` と、橋の口 `from_kind`・`to_kind`、後半の `complement`・`difference`・`intersection`・`symmetric_difference`・`union`・`insert`・`remove`・`set`・`toggle`・`iter`・`iter_names`、既存の要素の bit の値と宣言の順の対応を公開のパスだけで確かめる。`Cargo.toml` の `[[test]]` の節は無く、feature の条件なしで流れる | `cargo test -p fandhe-silicon-core --test backend_set_rows`（24 件）。`grep -c '#\[test\]' crates/core/tests/backend_set_rows.rs` |
| feature の組ごとの試験 | `crates/contract/tests/build_backends.rs` に、ビルドが持つ集合と要求の戻り値の試験がある。`[[test]]` の節は無く、`contract-core` の下でどの組でも流れる。期待の集合は `cfg` の属性で別に書く。含まれない種類の要求は、provider でも純粋な関数でも名前を含む `InvalidCombination` で拒まれる。含まれる種類は `Unsupported`・`DeviceUnavailable` で返る。`fault-injection` の下では provider の呼び出しの数を差で見る。device には触らない | `cargo test -p fandhe-silicon-contract --test build_backends`（既定の組で 8 件）。`--all-features` の組で、macOS 以外は 10 件・macOS は 9 件（`metal_feature_off_macos_is_not_counted` が macOS 以外だけで流れる） |
| `contract` の公開 module | `lib.rs` の `pub mod` は `cfg_gate_doctest`・`memory_free_doctest`・`callback_send_doctest`・`backend_metal`・`backend_vulkan`・`backend_cuda`・`backend_gl`・`backend_dx12_compute`・`build_backends`・`instance`・`surface`・`surface_handles`・`cpu_ops` | `grep -n 'pub mod' crates/contract/src/lib.rs` |
| 走る場所 | 本書の対象は device を使わない | — |

### 背後実装の module の条件

| feature | module | 条件 |
| ------- | ------ | ---- |
| `backend-metal` | `backend_metal` | feature だけ。macOS 以外では実装が空で、公開の項目を持たない（feature `native-handles` の下の返す型 `NativeDeviceObjects` は除く。module の `//!` のとおり） |
| `backend-vulkan` | `backend_vulkan` | feature かつ wasm32 でない。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） |
| `backend-cuda` | `backend_cuda` | feature かつ wasm32 でない |
| `backend-gl` | `backend_gl` | feature かつ wasm32 でない。公開の項目を持たない |
| `backend-dx12-compute` | `backend_dx12_compute` | feature かつ Windows の target。公開の項目を持たない |

### `enabled_backends()` が数える背後実装

| 背後実装 | 数える条件（`cfg!`） |
| -------- | -------------------- |
| Metal | feature `backend-metal` かつ macOS |
| Vulkan | feature `backend-vulkan` かつ wasm32 でない。Apple の target では feature `backend-vulkan-portability` も要る |
| CUDA | feature `backend-cuda` かつ wasm32 でない |
| GL | feature `backend-gl` かつ wasm32 でも Windows でもない。Apple の target では数えるが、ライブラリを開かずに部品の作成が理由を返す |
| DX12 の compute | 数えない |

## 完了の条件の確かめ（8/8）

8/8（#13564）で記録した。本リポで観測できる事実だけを書く（ポインタ: `docs/spec/05-tasks.md` の TASK-139）。結果は device を使わずに実行した値で、件数は実測。本体のコード（`src/`）と試験は変えていない。

### 成果物と本書の置き場の対応

| 成果物 | 置き場 | 本書の節 |
| ------ | ------ | -------- |
| 実装（集合の型） | `crates/core/src/backend_set.rs`・`crates/core/src/lib.rs` の `pub mod backend_set` | 「本リポの現状」の集合の型の行 |
| 実装（問合せと拒否） | `crates/contract/src/build_backends.rs`・3 つの背後実装の `request` の `check_backend_in_build` の呼び出し | 「本リポの現状」の背後実装の種類の不一致の行・集合の型の行 |
| テスト（集合の行） | `crates/core/tests/backend_set_rows.rs` と `backend_set.rs` の中の `#[cfg(test)]` | 「本リポの現状」の集合の行の試験の行 |
| テスト（feature の組） | `crates/contract/tests/build_backends.rs` | 「本リポの現状」の feature の組ごとの試験の行 |

### 確かめの表

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 集合の行の試験 | `cargo test -p fandhe-silicon-core --test backend_set_rows` | 24 passed・0 failed・0 ignored（終了コード 0） |
| 2 | 集合の module 内の試験 | `cargo test -p fandhe-silicon-core backend_set` | lib の試験 19 passed・0 failed（終了コード 0） |
| 3 | 公開の口 24 個が行の試験から呼ばれる | 口ごとに `grep -c "\b<名前>(" crates/core/tests/backend_set_rows.rs` | 24 個すべてが 1 回以上（最少は `from_name`・`from_kind`・`to_kind` の 3 回） |
| 4 | feature の組: 既定 | `cargo test -p fandhe-silicon-contract --test build_backends` | 7 passed（終了コード 0） |
| 5 | feature の組: `backend-vulkan` | `--features backend-vulkan` を付ける | 8 passed（終了コード 0） |
| 6 | feature の組: `backend-cuda` | `--features backend-cuda` を付ける | 8 passed（終了コード 0） |
| 7 | feature の組: Vulkan と CUDA | `--features backend-vulkan,backend-cuda` を付ける | 8 passed（終了コード 0） |
| 8 | feature の組: 背後実装の feature なし | `--no-default-features --features contract-core` を付ける | 7 passed（終了コード 0） |
| 9 | feature の組: 全 feature（Linux） | `--all-features` を付ける | 9 passed（終了コード 0） |
| 10 | macOS の組 | CI run `49066339436`（`701922dc312aabe05c33ffa3836a4471f080887e` の push）の job `make verify + build-profiles (macos-latest)` | 結論 success。件数はログを見ていないので書かない |
| 11 | wasm32 の型検査 | `cargo check -p fandhe-silicon-contract --target wasm32-unknown-unknown --tests` | 終了コード 0 |
| 12 | プロファイルごとのビルド | `make build-profiles` | 終了コード 0 |
| 13 | 公開 API の検査 | `make public-api-check`・`make public-name-check`・`make public-api-webgpu-check` | いずれも終了コード 0 |
| 14 | 依存の増減 0 | `git diff --stat e1fa320d829846af6d782e3951d312da7c5d296c f75b43a14bf489d2bca46674cc4a121dcdd77680 -- Cargo.lock deps-approved.toml Cargo.toml crates/core/Cargo.toml crates/contract/Cargo.toml` | 差なし。`git grep -n bitflags -- crates` は 0 件。`cargo tree -p fandhe-silicon-core -e normal --depth 1` は core 1 行のみ（外部依存 0） |
| 15 | unsafe の増減 0 | `git diff -U0 e1fa320d829846af6d782e3951d312da7c5d296c f75b43a14bf489d2bca46674cc4a121dcdd77680 -- crates scripts` の追加・削除の行のうち `unsafe` を含む行の数 | 0 |
| 16 | 取り込みの CI | 最後のコード・試験の変更（#22231）のマージコミット `701922dc312aabe05c33ffa3836a4471f080887e` の main の push の CI run `49066339436` | completed・success |
| 17 | 品質ゲート | `make check`・`make verify`・`make deny`・`make deps-check` | いずれも終了コード 0 |

- device の要る試験・`#[ignore]` の試験は含めない
- `make inventory-trace-check` は `docs/spec` の取得が要るので含めない
- 完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-139）

### 再実行の契機

上の表は、下の base の時点の記録。その後、`build_backends.rs` と `tests/build_backends.rs` は GL を数える条件を足した（TASK-2600 のポインタ）。今の条件は「`enabled_backends()` が数える背後実装」の表のとおり。Apple の target の Vulkan の条件も、後から足した（TASK-1514 のポインタ）。

次のいずれかが変わったときに、上の表を流し直す。

- `crates/core/src/backend_set.rs`・`crates/contract/src/build_backends.rs`
- 3 つの背後実装の `request` の `check_backend_in_build` の呼び出し
- `crates/core/tests/backend_set_rows.rs`・`crates/contract/tests/build_backends.rs`
- `crates/contract/Cargo.toml` の feature の定義
- `docs/spec` の gitlink

確かめた base は `f75b43a14bf489d2bca46674cc4a121dcdd77680`、`docs/spec` の gitlink は `65d7c1eb72676cb8a45a33cdf013906b6782faf9`。
