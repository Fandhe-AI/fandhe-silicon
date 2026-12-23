# 試験用の device（TASK-156）の公開 API の検査と完了の条件の確かめ

[stub-device.md](stub-device.md) の 2 つの節を、1 ファイルの大きさの上限のために主題で分けて移した。節の本文は原文のまま。本文の「上の」で指す節がこの頁に無いときは、stub-device.md の節を指す。

## 公開 API の検査（4/5）

### 置き場

`crates/core/src/device.rs` の module doc に、feature `test-support` の有無でコンパイルの成否が切り替わる doctest の対を置いた。公開のアイテムは増えていない。新しいスクリプト・make ターゲット・CI の step も足していない。
snippet は `use fandhe_silicon_core::stub_device::{StubDevice, StubDeviceProvider};` と、両方の型を引数に取る空の関数で、型が解決できるかだけを見る。形の先例は [feature-gate-compile-check](feature-gate-compile-check.md) の対。

### 組ごとの見え方

| 組 | doctest の扱い | 実行の出力 |
| -- | -------------- | ---------- |
| feature なし | `compile_fail`。`stub_device` が解決できず失敗することが期待どおり | `test crates/core/src/device.rs - device (line 13) - compile fail ... ok` |
| `--features test-support` | 通常の doctest。コンパイルして通る | `test crates/core/src/device.rs - device (line 13) ... ok` |
| `--all-features` | 同上 | 同上 |

snippet の import を存在しない名前に変えると有効側の doctest は `FAILED` になることを手元で確かめた（変更は戻してあり、差分に入っていない）。

### 流れる場所

| 側 | 場所 | 確かめた出力 |
| -- | ---- | ------------ |
| feature なし | `make build-profiles` の core を feature なしで試験する段（`scripts/build-profiles.sh:86` の `cargo test -p fandhe-silicon-core`）。CI は `verify` ジョブ（`.github/workflows/ci.yml:180`〜`:181`） | ログに `- compile fail ... ok` の行 |
| 有効 | `make verify` の `--all-features` の test。CI は `verify` ジョブ（同 `:176`〜`:177`） | ログに `... ok` の行 |

`make wasm-verify` の core の型検査は `cargo check --tests` なので、doctest は入らない。

### 確かめ方

- `cargo test -p fandhe-silicon-core --doc`（feature なし。`compile fail ... ok` の行）
- `cargo test -p fandhe-silicon-core --features test-support --doc`（`... ok` の行）
- `cargo test -p fandhe-silicon-core --all-features --doc`（同上）

### rustdoc の JSON での件数

`scripts/public-api-check.sh --emit-json <dir>` で 5 crate × 2 組（`production`・`all-features`）の 10 本を作り（`emitted:` の行が 10 本）、各 JSON の `index` で `crate_id` が 0 のアイテムのうち、`name` または再公開（`inner.use`・`inner.import`）の `name` が `StubDevice`・`StubDeviceProvider`・`stub_device` のものを `python3 -I` の短いスクリプトで名前ごとに数えた。`<dir>` は作業の後に消した。

| crate | `production` | `all-features` |
| ----- | ------------ | -------------- |
| core | 3 つの名前とも 0 件 | 3 つの名前とも 1 件 |
| contract | 3 つの名前とも 0 件 | 3 つの名前とも 0 件 |
| exec | 3 つの名前とも 0 件 | 3 つの名前とも 0 件 |
| upper | 3 つの名前とも 0 件 | 3 つの名前とも 0 件 |
| wasm-abi | 3 つの名前とも 0 件 | 3 つの名前とも 0 件 |

core の `all-features` の 1 件は、数え方が空振りでないことの陽性の対照になる。contract が core を再公開しないことは `git grep -c "pub use fandhe_silicon_core" -- crates` の出力が空（0 件）であることで確かめた。

### 既存の検査の結果

上の「流れる場所」と、この表の `ci.yml` の行番号は記録時点の値で、書き換えない。今の main（`e4386fe`）では `verify` ジョブの `make verify` が `:177`、`make build-profiles` が `:181`、`deny` ジョブの `make deny` が `:246`、`make upper-layer-check` が `:254`、`make wasm-verify` が `:262`、`make public-api-check` が `:303`、`make public-name-check` が `:318`、`make public-api-sdk-check` が `:324`、`make core-deps-check` が `:330`、`make public-api-webgpu-check` が `:336` である（`grep -nE 'run: make ' .github/workflows/ci.yml`）。

| 検査 | 呼ぶ CI のジョブ（`ci.yml`） | 結果 | 確かめたこと |
| ---- | ---------------------------- | ---- | ------------ |
| `make check` | `check` | 終了コード 0 | 整形の規約 |
| `make verify` | `verify`（`:176`） | 終了コード 0 | fmt・clippy・test（doctest を含む） |
| `make build-profiles` | `verify`（`:180`） | 終了コード 0 | feature の組ごとの build・test |
| `make deny` | `deny`（`:245`） | 終了コード 0 | cargo-deny・依存グラフの検査 |
| `make public-api-check` | `deny`（`:302`） | 終了コード 0。`documents=10 public_items_total=10160 wgpu_type_refs_total=0 wgpu_other_refs_total=0` | wgpu 系の参照が増えていない |
| `make public-name-check` | `deny`（`:317`） | 終了コード 0。`documents=10 name_hits_total=0 source_hits_total=0 field_hits_total=0` | `public-name-check.conf` の語に新しい名前が当たらない |
| `make public-api-webgpu-check` | `deny`（`:335`） | 終了コード 0。`blocking_wait_names_total=0` | 新しい公開の method の名前に `wait`・`blocking` の語が無い。この検査が見るのは本番の組から 1 つの feature を外した組で、`test-support` の裏の物は対象に入らない |
| `make public-api-sdk-check` | `deny`（`:323`） | 終了コード 0。`sdk_type_refs_total=0 common_declared_deps=0` | チップの SDK の参照が無い |
| `make core-deps-check` | `deny`（`:329`） | 終了コード 0。`unexpected=0 missing=0 forward_violations=0` | core の外部依存が 0 件で、feature の転送が変わらない |
| `make upper-layer-check` | `deny`（`:252`） | 終了コード 0。`forbidden_features=0` | 上の層が `test-support` を有効にしない |
| `make wasm-verify` | `deny`（`:260`） | 終了コード 0 | wasm32 の型検査 |

`Cargo.lock`・`deps-approved.toml` に差分は無い。

## 完了の条件の確かめ（5/5）

TASK-156 の 5/5（#7566）として、本リポで観測できる事実だけを記録する。GPU の実機のない Linux で流し、件数と出力は実測の値。本体のコードと試験は変えていない。

### 成果物と置き場の対応

| 成果物 | 置き場 |
| ------ | ------ |
| 実装 | `crates/core/src/stub_device.rs`。feature `test-support` の裏（`lib.rs` の `#[cfg(feature = "test-support")] pub mod stub_device;`）。上の「現状の形（2/5）」 |
| 振る舞いの試験 | `crates/core/tests/stub_device_request.rs`・`stub_device_memory.rs`・`stub_device_queue.rs` と `stub_device.rs` の `mod tests`。上の「試験（3/5）」 |
| 公開 API の検査 | `crates/core/src/device.rs` の module doc の doctest の対と、既存の公開 API の検査。上の「公開 API の検査（4/5）」 |

### 確かめ

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 実装が feature `test-support` の裏にある | `grep -n 'stub_device' crates/core/src/lib.rs`、`grep -n -A1 'stub_device_' crates/core/Cargo.toml`、feature なしの `cargo test -p fandhe-silicon-core` | `lib.rs` の `pub mod stub_device;` は cfg の直下。3 つの `[[test]]` は `required-features = ["test-support"]` だけを持つ。feature なしの実行に `Running tests/stub_device_` の行は 0 件 |
| 2 | 振る舞いの試験が通る | `cargo test -p fandhe-silicon-core --features test-support --test stub_device_request --test stub_device_memory --test stub_device_queue` と `--lib stub_device` | request 8・memory 11・queue 9・lib 4 がすべて `ok`、failed 0、ignored 0 |
| 3 | `--all-features` でも通る | 同じ組を `--all-features` で流す | request 8・memory 12・queue 10・lib 5 がすべて `ok`。`native-blocking-wait` の裏の分が memory・queue・lib で 1 件ずつ増える |
| 4 | 公開の契約に現れない（feature なし） | `cargo test -p fandhe-silicon-core --doc` | `test crates/core/src/device.rs - device (line 13) - compile fail ... ok` |
| 5 | 同（有効側） | `--features test-support --doc`・`--all-features --doc` | どちらも `test crates/core/src/device.rs - device (line 13) ... ok` |
| 6 | 公開 API の検査 | `make public-api-check` | 終了コード 0。`documents=10 public_items_total=10160 wgpu_type_refs_total=0 wgpu_other_refs_total=0` |
| 7 | 公開 API の名前の検査 | `make public-name-check` | 終了コード 0。`documents=10 name_hits_total=0 source_hits_total=0 field_hits_total=0` |
| 8 | WebGPU の語の検査 | `make public-api-webgpu-check` | 終了コード 0。`documents=2 blocking_wait_names_total=0 webgpu_names_total=0` |
| 9 | チップの SDK の参照 | `make public-api-sdk-check` | 終了コード 0。`sdk_type_refs_total=0 common_declared_deps=0` |
| 10 | core の外部依存と feature の転送 | `make core-deps-check` | 終了コード 0。`unexpected=0 missing=0 forward_violations=0` |
| 11 | 上の層が `test-support` を有効にしない | `make upper-layer-check` | 終了コード 0。`forbidden_features=0` |
| 12 | 背後実装と機材に依らない | `git grep -n 'backend-' -- crates/core/src/stub_device.rs`、`grep -c '#\[ignore'`（4 ファイル） | `backend-` の行は 0 件、`#[ignore` は 4 ファイルとも 0。試験は `crates/core` にあり、背後実装の feature を求めない。2・3 は GPU のない Linux で `ok` |
| 13 | CI で流れる場所 | `.github/workflows/ci.yml` | `verify` ジョブの `make verify`（`:176`〜`:177`）と `make build-profiles`（`:180`〜`:181`） |
| 14 | wasm32 の型検査 | `make wasm-verify` | 終了コード 0 |
| 15 | 外部依存 0 と unsafe | `cargo tree -p fandhe-silicon-core -e normal --depth 1`、`grep -n unsafe_code crates/core/src/lib.rs` | 依存の行は core 自身だけ。`#![forbid(unsafe_code)]` |
| 16 | 依存の記録 | `git diff --stat 56493bb^ origin/main -- Cargo.lock deps-approved.toml`、`make deps-check` | 差分は空。`deps-check` は終了コード 0 |
| 17 | 品質ゲート | `make check`・`make verify`・`make deny`・`make build-profiles` | すべて終了コード 0 |
| 18 | base の CI | `gh run list --branch main --commit 8736023d571a6b2f881e3d10169ba115d3db7e0d --workflow ci.yml` | run 41272447161、status `completed`、conclusion `success` |

### 再実行の契機

- `crates/core/src/stub_device.rs` を変えたとき
- 3 本の試験か `mod tests` を変えたとき
- `crates/core/src/device.rs` の doctest の対を変えたとき
- `Device`・`DeviceProvider`・`MemoryOps`・`CommandQueue`・`Capabilities` に必須の method が増えたとき
- `scripts/public-api-check.sh` などの検査を変えたとき
- `docs/spec` の参照先を進めたとき

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-156）。確かめた base は `8736023d571a6b2f881e3d10169ba115d3db7e0d`。

### 今の main（`e4386fe`）での流し直し

「再実行の契機」の最初の項目（`stub_device.rs` の変更）に当たる TASK-2956 の 1/3（#7590）の後に、上の表の方法を GPU のない Linux で流し直した。上の表は記録時点の値で、書き換えない。

| 上の # | 今の結果 |
| ------ | -------- |
| 2 | 試験は 4 本になった（`stub_device_compute` が加わった）。`--features test-support` で compute 10・memory 11・queue 9・request 8・lib 5 がすべて `ok`、failed 0、ignored 0 |
| 3 | `--all-features` で compute 10・memory 12・queue 10・request 8・lib 6 がすべて `ok` |
| 4・5 | feature なしの `--doc` は `device.rs - device (line 13) - compile fail ... ok`（21 passed）、`--features test-support --doc` と `--all-features --doc` は `device.rs - device (line 13) ... ok`（26・27 passed） |
| 6〜11 | `make public-api-check` は `public_items_total=10163`（記録時点は 10160）、ほかの `wgpu_*`・`*_hits_total`・`sdk_*`・`unexpected`・`missing`・`forward_violations`・`forbidden_features` は上の表と同じく 0。`make public-name-check`・`make public-api-webgpu-check`・`make public-api-sdk-check`・`make core-deps-check`・`make upper-layer-check` は終了コード 0 |
| 12 | `crates/core/src/stub_device.rs` の `backend-` は 0 件。4 本の試験の `#[ignore` は 0 |
| 14・16 | `make wasm-verify`・`make deps-check` は終了コード 0 |

落ちたものは無い。`make verify`・`make deny`・`make build-profiles` は流していない（CI の `verify`・`deny` ジョブで流れる）。

### main（`f72b280`）での流し直し

「再実行の契機」の最初の項目（`stub_device.rs` の変更）に当たる #7670（WebGPU の口の 2 鍵の値）と #7676（形式の鍵の行）の後に、上の表の方法を GPU のない Linux で流し直した。上の表と直前の流し直しは記録時点の値で、書き換えない。`--lib stub_device` の件数は、名前に `stub_device` を含む試験の数。流したのは `f72b280` に `StubDevice` の rustdoc の文言だけを直した変更（コードと doc テストは変えていない）を足した状態。

| 上の # | 今の結果 |
| ------ | -------- |
| 2 | `--features test-support` で compute 10・memory 11・queue 9・request 9・lib 11 がすべて `ok`、failed 0、ignored 0（各 `cargo test` の終了コード 0）。request は 8 から 9 に増えた（`query_ex` の試験が加わった） |
| 3 | `--all-features` で compute 10・memory 12・queue 10・request 9・lib 14 がすべて `ok`（終了コード 0） |
| 4・5 | feature なしの `--doc` は `device.rs - device (line 13) - compile fail ... ok`（39 passed）、`--features test-support --doc` は `device.rs - device (line 13) ... ok`（51 passed）、`--all-features --doc` も同じ行が `ok`（62 passed）。終了コードはいずれも 0 |
| 6〜11 | `make public-api-check` は `public_items_total=11752`（`--all-features` の値）、`wgpu_type_refs_total=0`・`wgpu_other_refs_total=0`。`make public-name-check` は `name_hits_total=0 source_hits_total=0 field_hits_total=0`、`make public-api-webgpu-check` は `documents=2 blocking_wait_names_total=0`、`make public-api-sdk-check` は `sdk_type_refs_total=0 common_declared_deps=0`、`make core-deps-check` は `unexpected=0 missing=0 forward_violations=0`、`make upper-layer-check` は `forbidden_features=0`。6 本とも終了コード 0 |
| 12 | `crates/core/src/stub_device.rs` の `backend-` は 0 件。4 本の試験の `#[ignore` は 0 |
| 14・16 | `make wasm-verify`・`make deps-check` は終了コード 0 |

落ちたものは無い。`make verify`・`make deny`・`make build-profiles` は流していない（CI の `verify`・`deny` ジョブで流れる）。
