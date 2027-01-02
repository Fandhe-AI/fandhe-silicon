# 比較基準の wgpu の置き場（TASK-7）の所在と現状の事実

比較基準の wgpu を基盤の外の別 workspace に置く仕組みについて、本リポのファイルと検査から説明できる事実を記録する。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-7。関連: AC-2・D-18。ポインタのみ）。spec の本文・値は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
版の値は、本リポの `baseline-wgpu/` の manifest・`Cargo.lock` から取ったものだけを書く。

## 製品 workspace を守る仕組み

| 仕組み | 事実 | 確かめ方 |
| ------ | ---- | -------- |
| wgpu 系・naga の禁止 | `deny.toml` の `[bans] deny` が `wgpu`・`wgpu-core`・`wgpu-hal`・`wgpu-types`・`naga` を拒否する | `deny.toml`、`make deny` |
| 全 feature の監査 | `deny.toml` の `[graph] all-features = true`。target は指定しないので全 target が対象 | `deny.toml` |
| 別 workspace の切り離し | ルートの `Cargo.toml` の `exclude = ["baseline-wgpu", "measure", "wasm"]`（`baseline-wgpu` が本書の対象。`measure` は測定専用の別 workspace、`wasm` は wasm32 向けの別 workspace）。製品の workspace の member は `crates/` の 4 crate | ルート `Cargo.toml` |
| 別 workspace の cargo-deny | `make deny` は `measure/` にルートの `deny.toml`、`baseline-wgpu/` に `baseline-wgpu/deny.toml` を `--config` で明示して `advisories bans licenses sources` をかける | `scripts/deny.sh` |
| 依存グラフの wgpu 系の検査 | `make deny` は、製品の workspace の依存グラフの wgpu 系 crate を狭い定義と広い定義で数える検査を呼ぶ（`baseline-wgpu/` には当てない）。検査のスクリプトには `--manifest-path` で本 workspace に当てる口がある | `scripts/deny.sh`、`scripts/dep-graph-wgpu-check.sh` |
| path の検査 | `make deny` は、workspace の依存グラフ（全 feature・全 target）の path が `crates/` の外を指していないことを検査する | `scripts/deny.sh` |
| 製品の依存グラフ | パッケージ 4・wgpu 系 0 件 | `cargo metadata --format-version 1 --all-features --locked` |

境界の案内は [workspace-boundary](workspace-boundary.md) を参照。

## 別 workspace の配置と骨格

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 置き場 | 本リポ内の非 member ディレクトリ `baseline-wgpu/`。自身の `[workspace]` と `Cargo.lock` を持つ | `baseline-wgpu/Cargo.toml` |
| member | `crates/smoke`（`baseline-wgpu-smoke`）と `crates/public-api`（`baseline-wgpu-public-api`）の 2 つ | `baseline-wgpu/Cargo.toml` |
| 外部依存 | `wgpu = "=30.0.1"`（完全固定）のみ | 両 member の `Cargo.toml` |
| lints | `unsafe_code = "forbid"`・`missing_docs = "warn"` | `baseline-wgpu/Cargo.toml` |
| 公開 API の lib | `baseline-wgpu-public-api` は、公開の struct の field、trait のメソッドの引数と戻り値、その trait の impl に wgpu の型を出す。製品の公開 API の検査を `scripts/public-api-check.sh --manifest-path baseline-wgpu/Cargo.toml` で当てる入力 | `baseline-wgpu/crates/public-api/src/lib.rs` |
| smoke bin | `wgpu::Instance` で全 backend のアダプタを列挙し、名前・backend・device type を標準出力へ出す。アダプタが 0 件のときは `0 adapter(s)` を出して正常終了する | `baseline-wgpu/crates/smoke/src/main.rs` |
| 検査の範囲 | `make verify`・`make check` はルートの workspace が対象で、本 workspace は範囲外。`make deny` は本 workspace に cargo-deny（設定は `baseline-wgpu/deny.toml`。ルートの `deny.toml` と違うのは wgpu 系の禁止を外した点だけ）と依存の承認の記録の検査をかけ、CI の `deny` ジョブも流す。ビルド・実行は範囲外 | `baseline-wgpu/deny.toml`、`scripts/deny.sh` |
| 依存の承認の記録 | `baseline-wgpu/deps-approved.toml`（ルートの `deps-approved.toml` には入れない）。検査は `make deny` が `scripts/deps-check.sh baseline-wgpu/Cargo.toml` を呼ぶ | `baseline-wgpu/deps-approved.toml` |
| 実行 | `cargo run --locked --manifest-path baseline-wgpu/Cargo.toml -p baseline-wgpu-smoke` | [baseline-wgpu/README.md](../baseline-wgpu/README.md) |

依存の追加・更新には、改めてユーザー承認が要る（[dependency-policy](../.claude/rules/dependency-policy.md)）。

## 版の記録

[wgpu-baseline-record](wgpu-baseline-record.md) の書式に沿った、本リポの実物から取った値（`basis` は run の設定から取る欄で、版の置き場には run が無いため空欄）。

| 欄 | 値 | 取り方 |
| -- | -- | ------ |
| `wgpu_baseline.version` | `30.0.1` | `baseline-wgpu/Cargo.lock` の `wgpu` の `version` |
| `wgpu_baseline.source` | `crates-io` | 同 `source` が crates.io の registry |
| `wgpu_baseline.lockfile_sha256` | `2b42260a29815b8911273102b65a09b93d49e69d9af59b2add487dea2437f896` | `sha256sum baseline-wgpu/Cargo.lock` |
| `wgpu_baseline.basis` | 未記入 | run の設定から取る欄 |

- `source` が `crates-io` のため、`git_repository`・`git_tag`・`git_commit` の欄は使わない
- `Cargo.lock` を更新したら `lockfile_sha256` の値も直す

## 確かめ方

worktree のルートで実行する。

- `make deny`: wgpu 系の禁止、path の検査、製品の依存グラフの wgpu 系の検査
- `cargo metadata --format-version 1 --all-features --locked`: 製品の依存グラフのパッケージ数と wgpu 系の有無
- `scripts/deps-check.sh baseline-wgpu/Cargo.toml`: 別 workspace の依存の固定と承認の記録の一致
- `sha256sum baseline-wgpu/Cargo.lock`: 版の記録の値との一致
- `cargo run --locked --manifest-path baseline-wgpu/Cargo.toml -p baseline-wgpu-smoke`: 別 workspace の bin のビルドと実行（ネットワークと実行環境が要る）
- `make verify`・`make check`・`make deps-check`: 製品側の品質ゲート

## CI での検査（1/4）

- `make baseline-verify`（`scripts/baseline-verify.sh`）が本 workspace に `cargo fmt --all --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked` を順に流す。`--all-features` は付けない
- CI の `deny` ジョブのステップで、`make baseline-positive-control` の後・`make upper-layer-check` の前に流れる。ジョブは足していない。`deny` ジョブの `timeout-minutes` は 30
- 確かめ方: `make baseline-verify`（記録の所在: TASK-1010）

## 腕の crate（2/4）

- member は 3 つ（`crates/gemm-arm`・`crates/public-api`・`crates/smoke`）。`crates/gemm-arm`（package `baseline-wgpu-gemm-arm`）は cooperative matrix の WGSL を持つ lib crate で、所在と現状の事実は [baseline-gemm-arm](baseline-gemm-arm.md)
- `crates/gemm-arm` は製品の `crates/core`（feature `test-support`）へ path で依存する。向きは `baseline-wgpu/` → 製品だけ
- `make deny` は本 workspace の deps-check を `scripts/deps-check.sh --allow-path-root crates baseline-wgpu/Cargo.toml` の形で呼ぶ（`crates/` 配下への path だけを免除する）
- 確かめ方: `make deny`、`make baseline-verify`（記録の所在: TASK-1010）

## MPS の腕の crate（TASK-1011 の 1/3）

- member は 4 つになった（`crates/mps` が増えた）。`crates/mps`（package `baseline-wgpu-mps`）は `crates/core`（feature `test-support`）へ path で依存する lib crate で、所在は [baseline-mps-arm](baseline-mps-arm.md)
- 確かめ方: `make baseline-verify`（記録の所在: TASK-1011）

## 描画の参照の腕（TASK-164）

`crates/gemm-arm` に、行列積の腕とは別に、描画の参照の画像を wgpu で作る経路を置く（crate の名前は行列積の腕のまま）。同じ crate の、描画の比較の wgpu の腕は [draw-gate](draw-gate.md)（TASK-855）。

| 項目 | 事実 |
| ---- | ---- |
| 置き場 | `baseline-wgpu/crates/gemm-arm/src/scene.rs`・`src/shaders/scene.wgsl`・`src/bin/scene-reference.rs`、試験は `tests/scene.rs` |
| 入力 | 製品の `crates/core` の `parity::draw_inputs`（頂点と行列のバイト列・描画先の大きさ・消去の値）。依存の行は変えていない |
| 描画 | `Rgba8Unorm` の描画先へ、三角形の並びを裏面を捨てずに描く。深度つき（`Depth32Float`・`Less`・書き込みあり）と深度なしの 2 枚 |
| 出力 | 引数のディレクトリに `depth.rgba`・`no-depth.rgba`（行優先・詰め物なし）と、使った入力の `vertices.bin`・`matrix.bin`。4 つのどれかが既にあれば何も書かずに失敗する |
| 背後実装 | Metal。`--vulkan` は Metal の無い環境で経路が動くことを確かめるための指定で、Metal の描画の確かめにはならない |

```bash
cargo run --locked --manifest-path baseline-wgpu/Cargo.toml -p baseline-wgpu-gemm-arm --bin scene-reference -- <既にあるディレクトリ>
cargo test --locked --manifest-path baseline-wgpu/Cargo.toml -p baseline-wgpu-gemm-arm --test scene
```

2 枚を描く試験は device が要るので `#[ignore]` 付きで、`make baseline-verify` では流れない。

### 参照を使う側の試験

| 確かめること | 置き場 |
| ------------ | ------ |
| Metal の背後実装で深度つきの組を描き、`depth.rgba` とバイト単位で一致する | `crates/contract/src/metal_scene_device_tests.rs` |
| Metal の背後実装で深度つきの組を 1 つの device で 5 回順に描き、5 枚が `depth.rgba` とも互いにもバイト単位で一致する。5 枚の SHA-256 を標準エラーに出す | `crates/contract/src/metal_scene_device_tests.rs` |
| プロファイルごとの `compute()`・`graphics()` の有無と、確保・記録先・2 種のパイプラインの作成の口 | `crates/contract/tests/backend_metal_offscreen_target.rs` |

device が要る試験は `#[ignore]` 付き。描画の照合は、同じ Mac で同じ版のソースから、先に参照を作ってから流す。参照の場所は環境変数 `FANDHE_SILICON_SCENE_REFERENCE_DIR` で渡し、無い・読めない・大きさが違う・入力のバイト列が違うときは失敗する。

```bash
mkdir <新しいディレクトリ>
cargo run --locked --manifest-path baseline-wgpu/Cargo.toml -p baseline-wgpu-gemm-arm --bin scene-reference -- <新しいディレクトリ>
FANDHE_SILICON_SCENE_REFERENCE_DIR=<新しいディレクトリの絶対パス> cargo test --locked -p fandhe-silicon-contract --features backend-metal,graphics,test-support,native-blocking-wait --lib metal_scene_device_tests -- --ignored
```

## 関連

[workspace-boundary](workspace-boundary.md)・[wgpu-baseline-record](wgpu-baseline-record.md)・[measurement-record](measurement-record.md)・[poc-carry-over](../.claude/rules/poc-carry-over.md)・[dependency-policy](../.claude/rules/dependency-policy.md)

## 今の値の補い（base d082bc1）

記録時点の表と既存の節は書き換えない。以下は base `d082bc1` で確かめた今の値。

| 節・行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 製品 workspace を守る仕組み（`別 workspace の切り離し`・`製品の依存グラフ`） | 製品の workspace の member は `crates/` の 4 crate → member は 5 crate（`crates/core`・`crates/contract`・`crates/exec`・`crates/upper`・`crates/wasm-abi`）。`exclude` は `["baseline-wgpu", "measure", "wasm"]` のまま | ルート `Cargo.toml` の `members`（14 行目）・`exclude`（19 行目）、`cargo metadata --format-version 1 --no-deps` の `workspace_members` |
| 別 workspace の配置と骨格の `member` | 2 つ（`crates/smoke`・`crates/public-api`）→ 3 つ（`crates/gemm-arm`・`crates/public-api`・`crates/smoke`）。`crates/gemm-arm` の所在は [baseline-gemm-arm](baseline-gemm-arm.md) | `baseline-wgpu/Cargo.toml` の `members`（10 行目） |
| 同 `外部依存` | `wgpu = "=30.0.1"` のみ → `crates/gemm-arm` はこれに加えて製品の `crates/core`（feature `test-support`）への path 依存を持つ。registry の外部依存は `wgpu` のまま | `baseline-wgpu/crates/gemm-arm/Cargo.toml` の `[dependencies]`（14〜16 行目） |
| 同 `lints` | `unsafe_code = "forbid"`・`missing_docs = "warn"` → ワークスペースの表（`baseline-wgpu/Cargo.toml` の 18〜20 行目）はそのままで、`crates/gemm-arm` は継承をやめて自前の `[lints]` を持つ（`unsafe_code = "deny"`・`unsafe_op_in_unsafe_fn = "deny"`・`missing_docs = "warn"`、clippy の `undocumented_unsafe_blocks`・`missing_safety_doc` は deny）。`public-api`・`smoke` の表は上の `forbid` のまま | `baseline-wgpu/crates/gemm-arm/Cargo.toml` の 22〜29 行目 |
| 同 `検査の範囲` の「ビルド・実行は範囲外」 | `make deny` は本 workspace のビルドをしない → 今は `make baseline-verify`（`scripts/baseline-verify.sh`）が本 workspace の fmt --check / clippy / test を流し、CI の `deny` ジョブが `make baseline-positive-control` の次のステップで呼ぶ。`make deny` はビルドをしないままで、`make verify`・`make check` は範囲外のまま | `.github/workflows/ci.yml` の 269〜271 行目、`scripts/baseline-verify.sh` |
| 同 `依存の承認の記録`、確かめ方の `scripts/deps-check.sh baseline-wgpu/Cargo.toml` | `scripts/deps-check.sh baseline-wgpu/Cargo.toml` を呼ぶ → `scripts/deps-check.sh --allow-path-root "${ROOT_DIR}/crates" "${ROOT_DIR}/baseline-wgpu/Cargo.toml"` の形で呼ぶ（`crates/` 配下への path だけを免除する）。手元で直接流すときは `scripts/deps-check.sh --allow-path-root crates baseline-wgpu/Cargo.toml` | `scripts/deny.sh` の 115〜116 行目 |
| 版の記録の `wgpu_baseline.lockfile_sha256` | `2b42260a29815b8911273102b65a09b93d49e69d9af59b2add487dea2437f896` → `c251f283868061522fa30deebf6ddcc2fb6671eaf26c4a819c06b93ac1c719c2`。`version`（`30.0.1`）・`source`（`crates-io`）は変わらない | `sha256sum baseline-wgpu/Cargo.lock` |

## 今の値の補い（base 5fa953d）

記録時点の表と既存の節は書き換えない。以下は base `5fa953d` で観測した今の値（実行環境は GPU なしの Linux）。

| 節・行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 別 workspace の配置と骨格の `member`（`:26`）と、前の補いの「3 つ」 | 3 つ（`crates/gemm-arm`・`crates/public-api`・`crates/smoke`）→ 4 つ（`crates/gemm-arm`・`crates/mps`・`crates/public-api`・`crates/smoke`） | `baseline-wgpu/Cargo.toml` の `members`（10 行目） |
| 同 `外部依存`（`:27`）と、前の補いの「registry の外部依存は `wgpu` のまま」 | registry の外部依存は `wgpu` のみ → `crates/mps` が macOS 向けだけ（`[target.'cfg(target_os = "macos")'.dependencies]`）で objc2 系 3 件（`objc2`・`objc2-metal`・`objc2-core-graphics`、どれも `=x.y.z` の完全固定）を持つ。承認の記録は `baseline-wgpu/deps-approved.toml` の 4 件（`wgpu` と上の 3 件。3 件の `used_by` は `baseline-wgpu-mps`）。`crates/mps` は製品の `crates/core`（feature `test-support`）への path 依存も持つ | `baseline-wgpu/crates/mps/Cargo.toml` の `[dependencies]` と macOS 向けの節、`grep -c '^\[\[approval\]\]' baseline-wgpu/deps-approved.toml`（4 が返る） |
| 同 `lints` | `crates/mps` は `crates/gemm-arm` と同じく継承をやめて自前の `[lints]` を持つ（`unsafe_code = "deny"`・`unsafe_op_in_unsafe_fn = "deny"`・`missing_docs = "warn"`、clippy の `undocumented_unsafe_blocks`・`missing_safety_doc` は deny）。`#[allow(unsafe_code)]` は `src/lib.rs` の `mod mps;` の宣言（49 行目）にだけ付く | `baseline-wgpu/crates/mps/Cargo.toml` の `[lints.*]`、`grep -n 'allow(unsafe_code)' baseline-wgpu/crates/mps/src/lib.rs` |
| 同 `macOS 向けの module` | `crates/mps` の `run_matmul`（`src/mps.rs`）は `#[cfg(target_os = "macos")]` の裏にあり、macOS でだけコンパイルされる。device の要る試験は `tests/mps_gate.rs` と `tests/mps_gate_f32_output.rs` の 2 本（どちらも `#[ignore]`） | `grep -n 'cfg(target_os' baseline-wgpu/crates/mps/src/lib.rs`、`grep -n 'ignore' baseline-wgpu/crates/mps/tests/mps_gate*.rs` |
| 版の記録の `wgpu_baseline.lockfile_sha256`（`:45`・`:96`） | `2b42260a29815b8911273102b65a09b93d49e69d9af59b2add487dea2437f896`（`:45`）、`c251f283868061522fa30deebf6ddcc2fb6671eaf26c4a819c06b93ac1c719c2`（`:96`）→ `7d9e6f969a39f9754eeb667b19e05635bae6628621b00ead86f232ffa9c5312a`。`version`（`30.0.1`）・`source`（`crates-io`）は変わらない | `sha256sum baseline-wgpu/Cargo.lock` |

## 今の値の補い（base 000f958）

記録時点の表と既存の節は書き換えない。以下は base `000f958` で確かめた今の値。

| 節・行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 別 workspace の配置と骨格の `外部依存`（`:27`）と前の補い | registry の外部依存は `wgpu` のみ（`crates/mps` は macOS 向けの objc2 系を持つ）→ `crates/gemm-arm` が `log`（`=0.4.34`。完全固定）も持つ。承認の記録は 5 件（`wgpu`・objc2 系 3 件・`log`） | `baseline-wgpu/crates/gemm-arm/Cargo.toml` の `[dependencies]`、`grep -c '^\[\[approval\]\]' baseline-wgpu/deps-approved.toml`（5 が返る） |

## 今の値の補い（base 9ee64d2）

記録時点の表と既存の節は書き換えない。以下は base `9ee64d2` に、TASK-1010 の 10/11 の変更を足した値。

| 節・行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 別 workspace の配置と骨格の `外部依存`（`:27`）と前の補い | `crates/gemm-arm` は `log` のほかに macOS 向けだけで objc2 系 3 件（`objc2`・`objc2-metal`・`objc2-core-graphics`、どれも `=x.y.z` の完全固定）も持つ。承認の記録は 5 件のままで、objc2 系 3 件の `used_by` は `baseline-wgpu-gemm-arm` と `baseline-wgpu-mps` | `baseline-wgpu/crates/gemm-arm/Cargo.toml` の macOS 向けの節、`grep -c '^\[\[approval\]\]' baseline-wgpu/deps-approved.toml`（5 が返る） |
| 版の記録の `wgpu_baseline.lockfile_sha256` | `7d9e6f969a39f9754eeb667b19e05635bae6628621b00ead86f232ffa9c5312a` → `43b5905d0ec5e9f4894b58a3e35a898cff0e10ac035f7fe5184575ef766ad1f3`。`version`（`30.0.1`）・`source`（`crates-io`）は変わらない | `sha256sum baseline-wgpu/Cargo.lock` |
