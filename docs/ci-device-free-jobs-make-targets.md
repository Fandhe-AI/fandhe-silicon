# 機材の要らないジョブの枠の検査と make ターゲットの対応

`ci.yml` のジョブと、呼ぶ make ターゲット・実体・検査の内容の対応を置く頁。
枠の全体は [ci-device-free-jobs](./ci-device-free-jobs.md) を指す。

## `ci.yml` が呼ぶ検査と make ターゲットの対応

`ci.yml` のジョブが `run` で呼ぶ make ターゲットを全件挙げる（`pr-title`・`ci-complete` は make を呼ばない）。ツールの導入・版の表示のステップは含めない。

| ジョブ ID | 呼ぶ make ターゲット | 実体 | 検査の内容 |
| --------- | -------------------- | ---- | ---------- |
| `check` | `make check` | `scripts/check.sh` | 整形・シェルの静的検査 |
| `test-hooks` | `make test-hooks` | `scripts/hooks/test-hooks.sh` | フックの回帰テスト |
| `test-hooks` | `make test-session-record-check` | `scripts/test-session-record-check.sh` | 回ごとの記録の形の検査の回帰テスト |
| `test-hooks` | `make test-metal-session` | `scripts/test-metal-session.sh` | Metal の実機の回の手順のスクリプトの回帰テスト |
| `test-hooks` | `make test-spirv-repro-check` | `scripts/test-spirv-repro-check.sh` | SPIR-V の再現を確かめる道具 `scripts/spirv-repro-check.sh` の回帰テスト（偽のコマンドと合成の入力だけ） |
| `test-hooks` | `make test-publish-check` | `scripts/test-publish-check.sh` | crate を公開する前に流す照合 `scripts/publish-check.sh` の回帰テスト（合成の workspace と文書だけ。[publish-check](./publish-check.md)） |
| `verify` | `make verify` | `scripts/verify.sh` | fmt・clippy・workspace の試験。試験の枠の記録から集計の表をジョブのログに出す（[test-frame](./test-frame.md)） |
| `build-profiles-1`・`build-profiles-2` | `make build-profiles-shard-1`・`make build-profiles-shard-2` | `scripts/build-profiles.sh` | feature の組ごとの build・clippy・test と wasm32 の check、`crates/wasm-abi` の scalar 版・simd128 版の release ビルド（成果物の在りかと wasm の先頭 4 バイトの確かめ）、core の feature なしの clippy・test、core の `test-support` だけの clippy・test |
| `verify` | `make build-profiles-shard-check` | `scripts/build-profiles-shard-check.sh` | `build-profiles` の分担に漏れ・重複・空が無く `ci.yml` が ubuntu と macOS の両方で全部を呼ぶことの検査（偽の cargo。何もビルドしない） |
| `verify` | `make test-build-profiles-shard-check` | `scripts/test-build-profiles-shard-check.sh` | 上の回帰テスト（合成の木と偽の cargo） |
| `verify` | `make darwin-clippy` | `scripts/darwin-clippy.sh` | macOS 向け（`aarch64-apple-darwin`）の clippy（`-D warnings`）を Linux で流す型検査。workspace の `--all-features`、契約の crate の `backend-metal` だけの組、契約の crate の `backend-vulkan` を含む 3 組の計 5 回 |
| `verify` | `make gl-target-check` | `scripts/gl-target-check.sh` | GL と DX12 の compute の背後実装のモジュールの型検査を Linux と Windows の 2 つの target で流し、期待する子だけがコンパイルされることを行ごとに出す（リンクしない） |
| `verify` | `make test-gl-target-check` | `scripts/test-gl-target-check.sh` | 上の回帰テスト（偽の cargo と、一時 workspace の実物の cargo・陽性対照） |
| `verify` | `make gl-windows-clippy` | `scripts/gl-windows-clippy.sh` | Windows 向け（`x86_64-pc-windows-msvc`）の clippy（`-D warnings`）を、契約の crate の `backend-gl` だけの組、共通の crate の `ext-interop` だけの組、契約の crate の `backend-dx12-compute` を含む組の 3 組で Linux で流す型検査（リンクしない） |
| `verify` | `make test-gl-windows-clippy` | `scripts/test-gl-windows-clippy.sh` | 上の回帰テスト（偽の cargo・rustup と、一時 workspace の実物の cargo・陽性対照） |
| `verify` | `make profile-test-count-check` | `scripts/profile-test-count-check.sh` | 契約の crate の試験 `stub_device_profiles` を、`build-profiles.sh` の 3 つのプロファイルの組に `test-support` を足した組で流し、通った本数と `graphics_` の試験の本数を期待と照らす（`record:` の行がログに残る。[profile-switch-check](./profile-switch-check.md)） |
| `verify` | `make test-profile-test-count-check` | `scripts/test-profile-test-count-check.sh` | 上の回帰テスト（合成の `build-profiles.sh` と偽の cargo）。本体と同じジョブで流す |
| `verify-macos` | `make verify` | `scripts/verify.sh` | `verify` と同じ fmt・clippy・workspace の試験を macOS で流す（`--all-features` に `backend-metal` が入る。`--ignored` は付けない） |
| `verify-macos` | `make build-profiles-shard-2` | `scripts/build-profiles.sh` | `build-profiles-2` と同じ分担を macOS で流す（`--all-features` の組を含む。Linux では macOS 向けの依存がビルドされない） |
| `test-hooks-macos` | `make build-profiles-shard-1` | `scripts/build-profiles.sh` | `build-profiles-1` と同じ分担を macOS で流す（`backend-metal` 単独の組を含む。フックの試験の後） |
| `verify-macos` | `make profile-test-count-check` | `scripts/profile-test-count-check.sh` | `verify` と同じ照合を macOS で流す（ComputeOnly の組が Metal の依存を実際にビルドする） |
| `verify-macos` | `make measure-verify` | `scripts/measure-verify.sh` | `deny-wasm` と同じ測定専用の別 workspace（`measure/`）の fmt / clippy / test / 依存の検査を macOS で流す（回帰テストは持たない） |
| `deny` | `make deny` | `scripts/deny.sh` | 依存（ライセンス・ソース・禁止対象）と workspace の path の検査、製品の依存グラフの wgpu 系 crate の検査（`record:` の件数がログに残る）、契約の crate のプロファイルごとの依存グラフの検査と陽性対照（`record:`・`positive-control:` の行がログに残る） |
| `deny-wasm` | `make measure-verify` | `scripts/measure-verify.sh` | 測定専用の別 workspace（`measure/`）の fmt / clippy / test / 依存の検査（回帰テストは持たない） |
| `deny-wasm` | `make wasm-verify` | `scripts/wasm-verify.sh` | wasm32 向けの別 workspace（`wasm/`）の fmt / clippy（ホストと wasm32）/ test / wasm32 の build / `crates/core` と `crates/contract` の試験の wasm32 型検査 / wasm32 のコンパイル試験の検査（[wasm32-compile-probe-check](./wasm32-compile-probe-check.md)）/ 依存の検査（回帰テストは持たない） |
| `deny-wasm` | `make wasm-build-check` | `scripts/wasm-build-check.sh` | wasm32 の cdylib（`crates/wasm-abi`）の 2 版の成果物の判別・公開の型の存在・simd128 がビルド時の cfg で決まることを行ごとに `match` / `mismatch` / `not-run` で出す（`make wasm-verify` の後のステップ。`mismatch` か `not-run` の行があれば失敗。[wasm32-build](./wasm32-build.md)） |
| `wasm-arm64` | `make wasm-verify` | `scripts/wasm-verify.sh` | wasm32 向けの別 workspace の fmt / clippy / test / build / `crates/core` と `crates/contract` の試験の wasm32 型検査 / wasm32 のコンパイル試験の検査（[wasm32-compile-probe-check](./wasm32-compile-probe-check.md)）/ 依存の検査（依存の取得もここ。後の 2 つは `--offline`） |
| `wasm-arm64` | `make wasm-size` | `scripts/wasm-size.sh` | glue 込みの量（gzip 後）を 8 組で測って閾値と比べる実物の測定 |
| `wasm-arm64` | `make wasm-node-check` | `scripts/wasm-node-check.sh` | wasm32 の `.wasm` を glue 越しに Node で呼び参照と照合する実物の実行 |
| `wasm-arm64` | `make wasm-web-load-check` | `scripts/wasm-web-load-check.sh` | web の出力を Node で読み込み 4 組 × 11 項目を判定する実物の実行（[wasm32-web-load-check](./wasm32-web-load-check.md)） |
| `wasm-arm64` | `make wasm-bundler-load-check` | `scripts/wasm-bundler-load-check.sh` | bundler の出力を Rspack で束ねて Node で読み込み 4 組 × 11 項目を判定する実物の実行（`wasm/node/bundler` で `npm ci --ignore-scripts` で入れた道具を使う。[wasm32-bundler-load-check](./wasm32-bundler-load-check.md)） |
| `deny-wasm` | `make wasm-backend-check` | `scripts/wasm-backend-check.sh` | 背後実装の feature を付けた wasm32 の cargo check・モジュールの有無・wasm32 の依存グラフのチップの SDK の件数（[wasm32-backend-check.md](./wasm32-backend-check.md)） |
| `deny-wasm` | `make test-wasm-compile-probe-check` | `scripts/test-wasm-compile-probe-check.sh` | wasm32 のコンパイル試験の検査 `scripts/wasm-compile-probe-check.sh` の回帰テスト（合成の `build-profiles.sh` と偽の cargo。実物の cargo は流さない。ネットワーク不要。[wasm32-compile-probe-check](./wasm32-compile-probe-check.md)） |
| `deny-wasm` | `make test-wasm-backend-check` | `scripts/test-wasm-backend-check.sh` | `scripts/wasm-backend-check.sh` の回帰テスト（合成の入力・偽の cargo と一時 workspace の実物の検査。ネットワーク不要） |
| `deny-wasm` | `make test-wasm-build-check` | `scripts/test-wasm-build-check.sh` | wasm32 の cdylib の 2 版の検査 `scripts/wasm-build-check.sh` の回帰テスト（合成の入力・偽の cargo と一時 workspace のダミーの crate。ネットワーク不要） |
| `deny-wasm` | `make test-wasm-size` | `scripts/test-wasm-size.sh` | glue 込みの量の測定の道具 `scripts/wasm-size.sh` の回帰テスト（合成の入力と偽のコマンド。wasm-bindgen の CLI は要らない） |
| `deny` | `make test-wasm-node-check` | `scripts/test-wasm-node-check.sh` | Node での照合の土台（`scripts/wasm-node-check.sh`）の回帰テスト（偽の node・wasm-bindgen・cargo と合成の結果） |
| `deny-wasm` | `make test-wasm-web-load-check` | `scripts/test-wasm-web-load-check.sh` | web の出力の Node での読み込みの検査 `scripts/wasm-web-load-check.sh` の回帰テスト（偽の node・cargo・wasm-bindgen と、本物の node で偽の glue を読む。ネットワーク不要。[wasm32-web-load-check](./wasm32-web-load-check.md)） |
| `deny-wasm` | `make test-wasm-bundler-load-check` | `scripts/test-wasm-bundler-load-check.sh` | bundler の出力の Rspack での束ねと Node での読み込みの検査 `scripts/wasm-bundler-load-check.sh` の回帰テスト（偽の node・cargo・wasm-bindgen と、本物の node で偽の glue を読む。ネットワーク不要。[wasm32-bundler-load-check](./wasm32-bundler-load-check.md)） |
| `deny` | `make deps-check` | `scripts/deps-check.sh` | 依存の `=x.y.z` 固定と承認の記録の一致 |
| `deny` | `make test-deps-check` | `scripts/test-deps-check.sh` | 上の回帰テスト |
| `deny` | `make test-inventory-trace-check` | `scripts/test-inventory-trace-check.sh` | 一覧と項目の対応の検査の回帰テスト（合成 fixture） |
| `deny` | `make test-texture-format-key-check` | `scripts/test-texture-format-key-check.sh` | テクスチャの形式の問合せの鍵の検査 `scripts/texture-format-key-check.sh`（make ターゲットなし）の回帰テスト（合成の入力。cargo があれば example の出力の形も確かめる。ネットワーク不要） |
| `deny` | `make test-feature-key-check` | `scripts/test-feature-key-check.sh` | 機能の問合せの鍵の検査 `scripts/feature-key-check.sh` の回帰テスト（合成の入力。`docs/spec` の取得は不要。ネットワーク不要） |
| `deny` | `make test-session-record-check` | `scripts/test-session-record-check.sh` | 上記 `test-hooks` と同じ回帰テスト |
| `deny` | `make test-perf-record-check` | `scripts/test-perf-record-check.sh` | run ごとの記録の形の検査の回帰テスト（`test-hooks` では流さない） |
| `deny` | `make ci-frame-check` | `scripts/ci-frame-check.sh` | `ci.yml` が枠の事実を保っているかの検査 |
| `deny` | `make test-ci-frame-check` | `scripts/test-ci-frame-check.sh` | 上の回帰テスト（合成 fixture） |
| `deny` | `make test-metal-session` | `scripts/test-metal-session.sh` | 上記 `test-hooks` と同じ回帰テスト |
| `deny` | `make public-api-check` | `scripts/public-api-check.sh` | 製品の workspace の crate の公開 API に wgpu 系の crate の型・経路が出ていないことの検査（走査した公開アイテムの数が `scanned:` / `record:` の行としてログに残る） |
| `deny` | `make test-public-api-check` | `scripts/test-public-api-check.sh` | 上の回帰テスト（合成 JSON と一時 workspace の実物の rustdoc の JSON） |
| `deny` | `make public-name-check` | `scripts/public-name-check.sh` | 製品の workspace の crate の公開アイテムの名前に語の一覧の語が出ていないことの検査（走査の件数が `scanned:` / `record:` の行としてログに残る） |
| `deny` | `make test-public-name-check` | `scripts/test-public-name-check.sh` | 上の回帰テスト（ダミーの語の合成 JSON・合成ソースと、一時 workspace の実物の rustdoc の JSON） |
| `deny` | `make public-api-sdk-check` | `scripts/public-api-sdk-check.sh` | 公開 API と共通の crate の依存にチップの SDK の crate が無いことの検査（件数が `scanned:` / `record:` の行としてログに残る） |
| `deny` | `make test-public-api-sdk-check` | `scripts/test-public-api-sdk-check.sh` | 上の回帰テスト（合成 JSON・合成 metadata・偽のコマンドと、一時 workspace の実物） |
| `deny` | `make core-deps-check` | `scripts/core-deps-check.sh` | 共通の crate の外部依存の一覧の完全一致と feature の転送の検査（件数が `scanned:` / `record:` の行としてログに残る） |
| `deny` | `make test-core-deps-check` | `scripts/test-core-deps-check.sh` | 上の回帰テスト（合成 metadata・偽のコマンド・一時 workspace の実物・TASK-13 の検査との突き合わせ） |
| `deny` | `make exec-deps-check` | `scripts/exec-deps-check.sh` | 下-2 の crate（`crates/exec`）の依存の向きの検査（依存の宣言・依存グラフ・ソースの crate 名。件数が `record:` の行としてログに残る） |
| `deny` | `make test-exec-deps-check` | `scripts/test-exec-deps-check.sh` | 上の回帰テスト（合成の metadata・tree、偽のコマンドと、一時 workspace の実物の cargo metadata / cargo tree） |
| `deny` | `make exec-surface-check` | `scripts/exec-surface-check.sh` | 下-2 の crate（`crates/exec`）のソースの字句と rustdoc の JSON の走査（`make exec-deps-check` の後のステップ。数えた件数が `record:` の行としてログに残り、違反があれば失敗） |
| `deny` | `make test-exec-surface-check` | `scripts/test-exec-surface-check.sh` | 上の走査の回帰テスト（合成の入力・実物の `crates/exec` を写した変異体・実物の下-2 を写した一時 workspace の変異体・陰性の対照・誤用の入力） |
| `deny` | `make doctest-error-code-check` | `scripts/doctest-error-code-check.sh` | doctest の `compile_fail,E…` のエラーコードを `RUSTC_BOOTSTRAP=1` の `cargo test --doc` で照合する（ソースは変更しない・ネットワーク不要） |
| `deny` | `make test-doctest-error-code-check` | `scripts/test-doctest-error-code-check.sh` | 上の回帰テスト（依存の無い一時 crate。正しいコードは通り誤ったコードは落ちること、素の stable では誤りが通る対照を確かめる） |
| `deny` | `make public-api-webgpu-check` | `scripts/public-api-webgpu-check.sh` | 契約のコアの公開面の WebGPU 系の検査（内容の (1)〜(5)〔TASK-241・TASK-155・TASK-313 のポインタ〕。件数が `scanned:` / `record:` の行としてログに残る） |
| `deny` | `make test-public-api-webgpu-check` | `scripts/test-public-api-webgpu-check.sh` | 上の回帰テスト（合成 JSON と一時 workspace の実物の rustdoc の JSON） |
| `deny` | `make baseline-positive-control` | `scripts/baseline-positive-control.sh` | 比較基準の別 workspace に依存グラフの検査と公開 API の検査を当てる陽性対照（`make deny` の後のステップ。検出の件数が `record:` の行としてログに残り、狭い定義・広い定義・公開 API のどれかが 0 件なら失敗） |
| `deny` | `make test-baseline-positive-control` | `scripts/test-baseline-positive-control.sh` | 上の回帰テスト（偽の検査で定義ごとの判定を、一時 workspace の実物の出力でも確かめる） |
| `deny` | `make baseline-verify` | `scripts/baseline-verify.sh` | 比較基準の別 workspace（`baseline-wgpu/`）の fmt / clippy / test（回帰テストは持たない） |
| `deny` | `make upper-layer-check` | `scripts/upper-layer-check.sh` | 上の層（`crates/upper`）と測定の workspace に 4 つの検査（unsafe の不在・チップの crate の不在・直接依存の許可リスト・測定の feature）を当てる（`make deny` の後のステップ。数えた件数が `record:` の行としてログに残り、違反があれば失敗） |
| `deny` | `make test-upper-layer-check` | `scripts/test-upper-layer-check.sh` | 上の検査の回帰テスト（合成の入力、一時 workspace の実物の cargo metadata、実物のリポジトリの合格） |
| `deny` | `make upper-source-check` | `scripts/upper-source-check.sh` | 上の層（`crates/upper`）のソースの字句の走査（`make deny` の後のステップ。数えた件数が `record:` の行としてログに残り、違反があれば失敗） |
| `deny` | `make test-upper-source-check` | `scripts/test-upper-source-check.sh` | 上のソースの走査の回帰テスト（実物の `crates/upper` を写した変異体・陰性の対照・誤用の入力・実物のリポジトリの合格） |
| `deny` | `make publish-config-check` | `scripts/publish-config-check.sh` | 公開しない crate の設定と、公開する crate の依存の向き・取得元・名前の検査（公開はしない。crates.io の索引を読む） |
| `deny` | `make test-publish-config-check` | `scripts/test-publish-config-check.sh` | 上の検査の回帰テスト（合成の入力と偽のコマンド。ネットワーク不要） |
| `deny` | `make test-dep-graph-wgpu-check` | `scripts/test-dep-graph-wgpu-check.sh` | 依存グラフの wgpu 系 crate の検査（`make deny` の中で流れる）の回帰テスト（合成 JSON・合成 tree と一時 workspace の実物の cargo metadata / cargo tree） |
| `deny` | `make test-public-api-diff` | `scripts/test-public-api-diff.sh` | 公開 API の差分の道具 `scripts/public-api-diff.sh` の回帰テスト（合成 JSON だけ） |
| `deny` | `make test-rerun-compare` | `scripts/test-rerun-compare.sh` | 前の記録と比べる道具 `scripts/rerun-compare.sh` の回帰テスト（合成の記録の部品だけ） |
| `deny` | `make test-record-summary` | `scripts/test-record-summary.sh` | 試験の枠の記録から集計を出す道具と、`make verify` の記録の扱いの回帰テスト（合成の部品と偽の cargo） |

- `test-hooks-macos` だけで、`/bin/bash` による直接実行のステップ（`scripts/hooks/test-hooks.sh` と、`scripts/test-session-record-check.sh`・`scripts/test-metal-session.sh`・`scripts/test-record-summary.sh`）がある
- `wasm-arm64` ジョブには、make ターゲットのほかに Node と wasm-bindgen の CLI の導入（版固定・SHA256 検証）と版の確認のステップがある
- `verify-macos` ジョブには、make ターゲットのほかに toolchain の導入と python3 の版の表示のステップがある（版の判定はせず、3.8 未満・欠落は `make verify` の集計の道具が終了コード 2 で失敗させる）。ruleset の必須チェックに登録している
- `deny` ジョブには、上の make ターゲットのほかに cargo-deny の導入・版の確認・jq / python3 の版の表示のステップがある（枠の検査ではないため表から外した）

### CI が呼ばない make ターゲット

| ターゲット | 理由（コード内の記述による） |
| ---------- | ---------------------------- |
| `help`・`doctor`・`setup` | 開発者向けの案内・環境確認・導入。検査ではない |
| `dep-graph-wgpu-check` | `make deny` の中で同じスクリプトを呼ぶので、別ステップにしない（`scripts/deny.sh`） |
| `profile-dep-graph-check` | `make deny` の中で同じスクリプトを呼ぶので、別ステップにしない（`scripts/deny.sh`） |
| `profile-dep-graph-positive-control` | `make deny` の中で検査の直後に同じスクリプトを呼ぶので、別ステップにしない（`scripts/deny.sh`） |
| `test-profile-dep-graph-check`・`test-profile-dep-graph-positive-control` | 本体は `make deny` の中で流れる。回帰テストは CI のジョブからは呼ばず、手元で流す（`CLAUDE.md` の品質ゲートの記述。[profile-dep-graph-check](./profile-dep-graph-check.md)） |
| `wasm-compile-probe-check` | `make wasm-verify` の中で同じスクリプトを呼ぶので、別ステップにしない（`scripts/wasm-verify.sh`） |
| `inventory-trace-check` | 入力が private 側にあり、本リポの CI には組み込まない（`ci.yml` の `deny` ジョブのコメント） |
| `feature-key-check` | 入力が private 側にあり、本リポの CI には組み込まない（`scripts/feature-key-check.sh` の先頭コメント）。回帰テストの `test-feature-key-check` は `deny` ジョブが呼ぶ |

`make wasm-verify`（上の表の `deny-wasm`・`wasm-arm64` の行）は `scripts/wasm-build-check.sh --cfg-only` を呼び、`cfg:` の行だけを出す（TASK-2954 のポインタ。[wasm32-build](./wasm32-build.md) を参照）。`make wasm-build-check`（全行）は CI から呼ばない（記録時点の記述。今は `deny-wasm` ジョブが呼ぶ）。

現状の `crates/` では `scripts/wasm-build-check.sh --cfg-only` の `cfg:` の行が `sites=5 label=match`（`record:` は `mode=cfg-only cfg_sites=5 not_run=0`、終了コード 0）になる。型の名前を渡す全行の経路で not-run になるのは `type:` の行だけで、上の表の `wasm-build-check` の行はこの点で記録時点の書き方のままになっている。上の表の `deny`・`wasm-arm64` の `make wasm-verify` の行が挙げる段のほかに、`make wasm-verify` は `crates/contract` の試験の wasm32 の simd128 の構成の clippy（`-D warnings`）と、`scripts/wasm-build-check.sh --cfg-only` の段（`crates/` の simd128 の cfg の検査）も流す（`scripts/wasm-verify.sh`。TASK-2954 のポインタ）。

今の値の補い（base 8c52335）: `make wasm-verify` は上の simd128 の構成の clippy の隣で、同じ feature の組（`--no-default-features --features contract-core,cpu-isa,cpu-ops,test-support`）の契約の crate の試験を simd128 なしの wasm32 でも clippy（`-D warnings`）にかける（`scripts/wasm-verify.sh`。`--target-dir` は `<target_directory>/wasm32-scalar`）。

今の値の補い（base 09a69f3）: `deny` ジョブは `make wasm-verify` の後のステップで `make wasm-build-check`（全行。`Makefile` の入口が共通の crate の型の名前を `--require-type` で渡す）も呼ぶ。`wasm-build-check` は上の「CI が呼ばない make ターゲット」の表から外した。その後の段落の「`make wasm-build-check`（全行）は CI から呼ばない」と、続く段落の「上の表の `wasm-build-check` の行は記録時点の書き方のまま」は記録時点の書き方のまま。

`scripts/session-record-check.sh`・`scripts/metal-session.sh`・`scripts/record-summary.sh`・`scripts/public-api-diff.sh`・`scripts/rerun-compare.sh`・`scripts/spirv-repro-check.sh` の本体は引数が要るため make ターゲットを持たない（各スクリプトの先頭コメントと [makefile](../.claude/rules/makefile.md)）。
