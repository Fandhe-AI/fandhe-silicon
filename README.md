# fandhe-silicon

fandhe-ai・vector-db・fandhe-3d で共用する、独立した低レイヤーの CPU／GPU 基盤
（device・メモリ・実行・同期・能力問合せ・診断）の実装リポジトリです。
Metal・Vulkan・CUDA を背後実装とし、wgpu を依存関係から外せる状態を目指します。

開発基盤は [Fandhe-AI/template-dev](https://github.com/Fandhe-AI/template-dev) から作成しています。
実装言語は Rust（edition 2024・stable）で、workspace と crate の骨格の上に、共通の型と Metal と CUDA と Vulkan の背後実装の一部を置いています（外部依存は `crates/contract` の macOS 向けの Metal の依存と、wasm32 以外の `cudarc`（CUDA）・`ash`（Vulkan）・`libloading`（GL）だけ）。

## 仕様（`docs/spec`）

仕様・フェーズ文書は private リポジトリ `Fandhe-AI/fandhe-silicon-spec` を `docs/spec` に
submodule として置いています（閲覧には権限が必要です）。

認証の無い環境での clone が失敗しないよう `.gitmodules` で `update = none` を指定しているため、
`git clone --recurse-submodules` や `git submodule update --init` では取得されません。
spec リポジトリへの読み取り権限がある環境で、次のように明示的に取得します。

```bash
git -c submodule.docs/spec.update=checkout submodule update --init docs/spec
```

参照の更新は `update-external.yml` が日次で PR を作成します（後述の「CI」）。

## ライセンス

MIT OR Apache-2.0 のデュアルライセンスです（[LICENSE-MIT](./LICENSE-MIT) / [LICENSE-APACHE](./LICENSE-APACHE)）。

## crate 構成

3 段（下-1・下-2・上）と、3 段で受け渡す型を置く共通 crate の 4 crate 構成です。
公開名・crates.io への公開は未定のため、全 crate を `publish = false` としています。

| パス | crate | 役割 |
|---|---|---|
| `crates/core/` | `fandhe-silicon-core` | 共通の型（device・メモリ・実行・同期・能力問合せ・診断）。外部 crate に依存しない。SHA-256 の関数（`hash`）とパイプライン生成の入力の型と引数の宣言の型とキャッシュキーの型と引数の宣言の検査の純粋関数（C4〜C8 の `validate_dispatch_operands`・C1・C3 の `validate_declared_operands`・続けて呼ぶ `validate_operands`）（`execution`）とバッファの引数検査の純粋関数（`memory`）とテクスチャを作る操作の trait `TextureOps`・コピーの転送元・転送先の指定の型 `TextureCopySpec`・`TextureOrigin`・view の型 `TextureView`・テクスチャと view の破棄の操作・サンプラーを作る操作（`texture`）とサンプラーの記述子の値の型・記述子・handle・比較関数の型（`sampler`）と device の口 `Device::textures()`（`device`）を条件なしで公開する。feature `test-support` の裏に検証用の道具（`parity`）と試験の枠（`test_frame`。宣言・実行の可否・結果のラベルの決定・組み合わせごとの集計・試験ごとの記録の部品と書き出し）と流し直しの照合の型と実行の口（`rerun`）と能力の問合せの共通の規則の試験の部品（`capability_rule`）と能力の表の鍵と値の検査の道具（`capability_table_check`）と形式の問合せの検査（`texture_format_query_check`）と試験用の device と provider（`stub_device`）と dispatch の検査の入力の組（`dispatch_inputs`）と経路の突き合わせの値の型と 1 回の呼び出しの照合と呼び出しの数え上げ（`route_evidence`）と PTX の命令の検索の純粋関数（`ptx_search`）と結果を 1 行ずつ出す例（`ptx_search_lines`）がある。feature `artifact-inspection` の裏に成果物の検査の口の trait `ArtifactHooks`（`artifact`）と `Device::artifact_hooks()` がある。デバッグ用のマーカーとグループの操作も `graphics` の trait にあり、名前の検査 `check_debug_label` も公開する |
| `crates/contract/` | `fandhe-silicon-contract` | 下-1: チップごとの薄い呼び出し。Metal・Vulkan・CUDA の背後実装を `backend-*` feature で持つ。`cpu-ops` の裏に CPU の演算（`cpu_ops`。wasm32 の simd128 版・aarch64 の NEON 版・部分 Top-k の 2 メソッドと番兵を含む）を持つ |
| `crates/exec/` | `fandhe-silicon-exec` | 下-2: 共通の操作と代わりの実行。`core` のみに依存する。公開の型 `OptIn`・`Route`・`OpId`・`UnavailableReason`・`RouteReport`・`Outcome`・`F32DenormalReport`・`F32DenormalBehavior`・`F32DenormalBasis`・`F16FmaOperands`・`SubgroupSumU32Operands`・`SubgroupSumF32Operands`・`AtomicAddOperands`、下-2 の値 `Exec`（`new`・`deny_by_default`・`default_opt_in`）と入口を呼ぶ前に経路の報告を返す `query_route` と 7 つの入口（`f16_fma`・`subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add`・`external_interop_shared_memory`・`hardware_ray_tracing`・`unified_memory_sharing`）を持つ。試験用の feature `fault-injection`（core の同名 feature へ転送・既定では無効）の下に `Exec::force_unsupported` と `UnavailableReason::ForcedUnsupported`、`Exec::inject_denormal`・`DenormalInjection`・`F32DenormalBasis::Injected` を持つ。計算の経路を持たない 2 つの入口 `integer_dot_product`・`atomic_outside_add` と理由の値 `UnavailableReason::OutsideVocabulary` も持つ。`external_interop_shared_memory`・`hardware_ray_tracing`・`unified_memory_sharing` は報告つきの `Ok(Outcome::Unavailable { .. })` を返し、識別子の一覧の定数 `SEMANTICS_NOT_PRESERVABLE` を持つ。4 つの入口は最初に要素数と出力の数を長さの検査（`length`）で調べる。4 つの入口は経路 `Route::Cpu` で host で計算し（`cpu`）、device の形では buffer を読み出して計算し書き戻す（`device_cpu`。feature `native-blocking-wait` の下）。f32 の非正規化数を判定して (操作, 経路) ごとに保持する（`denormal`）。小さな行列積の 2 つの入口も持つ（`docs/exec-small-matmul.md`） |
| `crates/upper/` | `fandhe-silicon-upper` | 上: wgpu 風の層。`#![forbid(unsafe_code)]`。公開の型: device・adapter・queue・記録先・投入前の値・投入の印・compute のパス・compute のパイプライン・束縛の組・バッファ・問合せの組・下-2 の窓口・instance の窓口（feature `sync-request`）。`UpperDevice` は compute の操作の口（`compute_ops`）と描画の操作の口（`graphics_ops`。既定では無効の feature `graphics` で有効になり、`core` の同名 feature へ転送する）を返し、口を持たない device では `Unsupported` を返す |

依存の向きは `contract → core` / `exec → core` / `upper → core, exec` です。
`unsafe` と FFI は `contract` の backend モジュール・`cpu_ops` の NEON の module・別 workspace（`baseline-wgpu/`・`measure/`）の比較の腕の crate に閉じ込め、製品のそれ以外の crate は `#![forbid(unsafe_code)]` です。形は [docs/unsafe-policy.md](docs/unsafe-policy.md) にあります。

`fandhe-silicon-contract` の feature:

| feature | 既定 | 内容 |
|---|---|---|
| `contract-core`・`cpu-isa`・`cpu-ops` | ✓ | CPU のみの構成 |
| `backend-metal`・`backend-vulkan`・`backend-cuda` | | 各 GPU の背後実装。いずれも `contract-core` を有効にする（`--no-default-features` でも共通契約の入口は含まれる）。`backend-vulkan`・`backend-cuda` は `wasm32` では有効にならない。Apple の target では、`backend-vulkan` だけでは Vulkan の背後実装の module を含めない |
| `backend-vulkan-portability` | | Apple の target で Vulkan の背後実装の module を含める（既定では無効）。`backend-vulkan` を有効にする。ほかの target では `backend-vulkan` と同じ（[docs/vulkan-apple-build.md](docs/vulkan-apple-build.md)） |
| `backend-gl` | | GL（GLES）の背後実装。既定では無効。`contract-core` と `wgsl` を有効にする。`wasm32` ではモジュールが無い。公開の項目を持たない。Windows 以外では `enabled_backends` が GL を数え、`BundledInstance::new`・`request_with` が端末の EGL を開く（Apple の target では開かない。[docs/gl-egl-context.md](docs/gl-egl-context.md)） |
| `backend-dx12-compute` | | DX12 の compute の背後実装。既定では無効。`contract-core` と `sync-request` を有効にする。Windows の target でだけ、公開の項目を持たないモジュール `backend_dx12_compute` をコンパイルする |
| `graphics`・`ext-interop`・`native-blocking-wait` | | 描画・外部 API との相互運用・ブロッキング待機 |
| `wgsl` | | WGSL のソースの解析の module。`core` の同名 feature へ転送する（既定では無効）。`backend-metal`・`backend-cuda`・`backend-gl` はこの feature を有効にする |
| `native-handles` | | Metal の背後実装の能力の問合せで、ネイティブの物を受け渡す device の行の値を選ぶ（既定では無効・空の feature） |
| `sync-request` | | `core` の同名 feature へ転送し、`core` の同期の `request` の口（`device::DeviceProvider`）と、instance・adapter のその場で返す口（`instance::SyncInstance`・`SyncAdapter`・`AdapterList`）を載せる（既定では無効）。`contract-core` も有効なら、`contract` の、記述子と要求から device を作る関数（`instance::request_with`）も載せる。`backend-*` が有効にする |
| `test-support`・`fault-injection`・`artifact-inspection`・`api-validation`・`shader-validation`・`hot-reload` | | テスト・診断専用（本番ビルドに含めない）。`hot-reload` は `core` の同名 feature（作成済みのパイプラインの中身を差し替える操作と、その能力の鍵）へ転送する。`api-validation` は `core` の同名 feature（device を包む検証の層）へ転送する。`shader-validation` は `core` の同名 feature（パイプラインごとのシェーダーの検証の指定）へ転送し、Metal の背後実装では `objc2-metal` の header の feature `MTLPipeline`・`MTLFunctionLog` も有効にする。`test-support` は `core` の同名 feature（検証用の道具）へ、`fault-injection` は `core` の同名 feature（故障の差し込み口）へ転送する。`artifact-inspection` は `core` の同名 feature（成果物の検査の口）へも転送する。`artifact-inspection` は `backend-metal`（したがって `contract-core`）も有効にするため、`--no-default-features` でこの feature だけを選んでも Metal の背後実装と共通契約の入口が含まれる |

wgpu 系（`wgpu`・`wgpu-core`・`wgpu-hal`・`wgpu-types`）と `naga` は `deny.toml` で依存グラフへの混入を禁止しています。

## 構成

| パス | 役割 |
|---|---|
| `wasm/` | wasm32 向けの別 workspace（TASK-22）。cdylib `wasm-glue`（`wasm/crates/glue/`）が `crates/contract` に path で依存する。bin `wasm-parity-host`（`wasm/crates/parity-host/`。GEMM・部分 Top-k・要素ごと演算の入力とネイティブの参照と CPU 参照をファイルに書く）が `crates/contract` と `crates/core` に path で依存する（向きは wasm/ → 製品だけ）。製品の依存グラフに入らない（ルート `exclude`）。外部依存は wasm-bindgen の 1 件（wasm32 向けにだけ宣言）。`make wasm-verify` が検査し、CI の `deny-wasm` ジョブも呼ぶ |
| `measure/` | 測定専用の別 workspace（TASK-6・TASK-27）。共有 crate `measure-perf`（`measure/crates/perf/`）に標本・run ごとの統計・run 間の集計・run ごとの記録の書き出し・記録を読んで run 間の集計を出すコマンド `across-runs`・記録のパスを引数で受けてラベルを再現するコマンド `variation-replay` を置く。検出の結果を数える crate `measure-detect`（`measure/crates/detect/`: 変異体ごとの分類・検出率の下限・上限とセルのラベル・件数を引数で受けて下限・上限を出すコマンド `detect-bounds`・無害な変異体ごとの分類・偽陽性率の下限・上限とラベル・経路ごとの合算と全経路で未達の読み・成功基準の集約と 1 行の JSON の書式・件数を引数で受けて集約を 1 行の JSON で出すコマンド `detect-aggregate`・子プロセスを起動して終了・signal・打ち切りを区別して返し出力を上限つきで取り込む supervise（Unix のみ）・`cargo test` の出力から試験ごとの結果と signal の番号を読む testout・基準と変異体の run から陽性・陰性・完走しない・型で拒否を返す d1（Unix のみ）・作業ツリーで cargo のビルドと試験を流して判定の入力を作る run_tree と、型で拒否を作り直しの対象とする is_rebuild_target（Unix のみ）・基準と変異体の作業ツリーを引数で受けて判定を 1 行の JSON で出すコマンド detect-d1（Unix のみ）・検出手段の一覧表の型と 1 行の JSON の書式 `means_table`・測定ごとの台帳 `Ledger` と経路ごとに当てた列の読み出し・一覧表を期待と照らす `check_expectations` と、一覧表を引数で受けて照らし 1 行の JSON で出すコマンド `detect-means-table`・変異体の一覧の型と JSON の書き出し・読み込み `manifest`・一覧の SHA-256 と凍結の記録の書き出し・読み込み・照らし `freeze`〔`crates/core` に path で依存する〕・2 つの一覧の差を種類別に出す `manifest_diff`・一覧の件数と内訳・無害な要素の審査の記録・`observations` の ID を期待と照らす `manifest_check`・一覧と凍結の記録のファイルを引数で受けて検査・凍結の記録の書き出し・照らし・差を出すコマンド `detect-manifest`・審査の確認の記録の型と JSON の書き出し・読み込み `review_record`・一覧と審査の確認の記録を突き合わせて違反を出す `review_check`・一覧と審査の確認の記録のファイルを引数で受けて違反を出すコマンド `detect-review`・順序の記録の型と JSON の書き出し・読み込み `order_record`・順序の記録と一覧と凍結の記録を照らして違反を返す `order_check`・作業の場の記録・規則の型と JSON の書き出し・読み込みと、見てはいけない物の混入の違反を返す `view_check`・順序の記録と一覧と凍結の記録のファイル、作業の場の記録と規則のファイルを引数で受けて違反を出すコマンド `detect-order`・順序の逆転・混入・凍結の後の作り直しの見本の試験と `detect-order` の境界の入力の試験）と、CPU の演算の時間を腕ごとに測って記録を書く crate `measure-cpu-ops-arm`（`measure/crates/cpu-ops-arm/`: bin `cpu-ops-arm`）、Metal 直接の GEMM の腕の crate `measure-metal-gemm-arm`（`measure/crates/metal-gemm-arm/`: bin `fetch-kernel-source`・macOS 向けに Metal を直接呼んで GEMM の門の 1 セルを投入する腕。`unsafe` は `src/metal.rs` だけ。門の 1 セルを device で流す試験は `#[ignore]` 付き。cooperative matrix の GEMM の MSL と起動の形は `src/coopmat.rs`〔TASK-1009〕。MSL から作った metallib で `G7` のセルを投入する `run_g7` と、その橋の `src/metallib.rs` も持つ。実行時に照らすソースで 1 セルを投入する腕も持つ）と、実行時に受けるカーネルの一覧の検査と受け付けの crate `measure-kernel-accept`（`measure/crates/kernel-accept/`: 一覧のファイルの形の検査・入口名の抜き出し・bin `accept-kernel`。受け付けの device の試験は `#[ignore]` 付き）も置く。時刻の分解能を測る crate `measure-clock-resolution`（`measure/crates/clock-resolution/`: bin `clock-resolution`・bin `gpu-resolution`。`measure-perf`・`measure-metal-gemm-arm`・core に path で依存する。TASK-2950）・上の層を通す経路と下-1 を直接呼ぶ経路に同じ dispatch の入力を流して記録の時点の結果を比べる crate `measure-upper-dispatch`（`measure/crates/upper-dispatch/`。TASK-2403・CUDA の `CudaC` のカーネルの組み立て TASK-2425）も置く。製品の依存グラフに入らない（ルート `exclude`）。外部依存は `measure-metal-gemm-arm` が macOS 向けに宣言する `objc2` 系 3 件だけ（`measure-perf` の試験が `crates/core` を dev-dependency で使い、`measure-cpu-ops-arm` が `crates/contract` と `crates/core` に path で依存し、`measure-metal-gemm-arm` が `crates/core` に path で依存し、`measure-kernel-accept` が `crates/core` と `measure-metal-gemm-arm` に path で、macOS 向けに `crates/contract` に path で依存し、`measure-upper-dispatch` が `crates/core`・`crates/upper`・`crates/contract` に path で依存する）。`make measure-verify` が検査し、CI の `deny-wasm` ジョブも呼ぶ。行列積の性能の run の計画と CPU の参照の書き出し・回の流れ・所要時間の見積もり・run の記録・集計を持つ crate `measure-gemm-perf`（`measure/crates/gemm-perf/`: bin `gemm-perf`。core の `test-support` と `measure-perf` に path で依存する。TASK-1065）と、シェーダーの検証の有無の測定の行を run の記録にし、腕の間で比べる crate `measure-validation-cost`（`measure/crates/validation-cost/`: bin `validation-cost`。core と `measure-perf` に path で依存する。TASK-1571）を置く。CUDA の cubin の命令の件数を記録にし、記録どうしと run の記録を照らす crate `measure-cuda-code`（`measure/crates/cuda-code/`: bin `cuda-code`。core・`measure-perf`・`measure-detect` に path で依存する。TASK-2972）も置く。描画の比較の記録の行を集めて合否を出す crate `measure-draw-gate`（`measure/crates/draw-gate/`: bin `draw-gate`。TASK-855）も置く。 |
| `baseline-wgpu/` | 比較基準の wgpu を置く別 workspace（TASK-7）。基盤の依存グラフに入らず、`make deny` が cargo-deny（`baseline-wgpu/deny.toml`）と依存の承認の記録を検査する（ビルドはしない）。`make baseline-verify` が fmt / clippy / test を流す。外部依存は wgpu（完全固定）と、MPS の腕の crate が macOS 向けだけで持つ objc2 系 3 件（完全固定）で、アダプタ列挙の smoke bin と、cooperative matrix の WGSL の腕の lib crate（`crates/core` へ path で依存。device の経路と門の run の bin を持つ）と、MPS の腕の lib crate（`crates/core` へ path で依存。macOS 向けの `run_matmul` と objc2 系の依存を持つ）。今の値の補い（base 5fa953d）・実行時に照らす WGSL の経路・Metal で直接流す経路（TASK-1010） |
| `crates/` | Rust の crate（前述の「crate 構成」） |
| `Cargo.toml`・`Cargo.lock` | workspace 定義（edition・ライセンス・lint を一元管理）とロックファイル |
| `rust-toolchain.toml` | ツールチェーンの単一真実源（stable + rustfmt / clippy） |
| `deny.toml` | cargo-deny の設定（アドバイザリ・ライセンス・取得元・wgpu 系の禁止）。`baseline-wgpu/deny.toml` は wgpu 系の禁止だけを外した別 workspace 用 |
| `deps-approved.toml` | 依存の承認の記録（`make deps-check` が宣言済みの外部依存と突き合わせる。書式は同ファイル先頭） |
| `CLAUDE.md`・`.claude/agents/`・`.claude/rules/`・`.claude/settings.json` | Claude Code 用のリポジトリ案内・subagent 定義・規約・hooks |
| `.claude/workflows/` | `implement-issue-tree` の workflow（スキル内スクリプトへの symlink） |
| `.agents/skills/`・`.claude/skills/` | エージェント用スキル（`skills-lock.json` で管理する外部取得物。`.claude/skills/` は `.agents/skills/` への symlink） |
| `Makefile` | `scripts/` を呼ぶだけの薄い入口（`make help` で一覧） |
| `scripts/` | 処理の実体（`help` / `doctor` / `setup` / `check` / `verify` / `build-profiles` / `deny` / `deps-check` / `test-deps-check` / `inventory-trace-check` / `test-inventory-trace-check` / `texture-format-key-check`（make ターゲットなし・直接実行）/ `test-texture-format-key-check` / `feature-key-check` / `test-feature-key-check` / `session-record-check`（make ターゲットなし・直接実行）/ `test-session-record-check` / `perf-record-check`（make ターゲットなし・直接実行）/ `test-perf-record-check` / `record-summary`（make ターゲットなし・直接実行）/ `test-record-summary` / `spirv-repro-check`（make ターゲットなし・直接実行）/ `publish-check`（make ターゲットなし・直接実行）/ `test-publish-check` / `metal-session`（make ターゲットなし・直接実行）/ `test-metal-session` / `hooks/test-hooks`）。Make なしでも直接実行できる |
| `scripts/hooks/` | lefthook から呼ばれる Git hooks の実体 |
| `lefthook.yml` | Git hooks 定義（pre-commit / commit-msg）。編集方針は `.claude/rules/git-hooks.md`（フックの時間予算と CI との役割分担） |
| `.editorconfig`・`.editorconfig-checker.json` | 文字コード・改行・インデントの宣言と、その検査の除外設定（ライセンス本文は除外） |
| `.shellcheckrc` | shellcheck が `source` 先（`scripts/lib.sh`）を追って検査するための設定 |
| `.envrc`・`.env.example` | direnv による `.env` の読み込みと、その雛形 |
| `.mcp.json` | Claude Code のプロジェクト共有 MCP サーバー定義（ベースは空） |
| `docs/contract/` | 契約の明文のまとめ（置き場と書式は同ディレクトリの README）と、形を決める作業の手順書（`procedure.md`） |
| `docs/workspace-boundary.md` | 製品 workspace の境界（members・依存から外すもの・外部 workspace からの持ち込みの扱い）・今の値の補い（base 5ea11ff） |
| `docs/wgpu-baseline-record.md` | 比較用の run に残す wgpu の版の記録の書式 |
| `docs/baseline-wgpu.md` | 比較基準の wgpu の置き場（TASK-7）の所在・製品 workspace を守る仕組み・別 workspace の配置・版の記録・確かめ方・CI での検査（1/4）・腕の crate（2/4）・今の値の補い（base d082bc1）・今の値の補い（base 5fa953d） |
| `docs/baseline-gemm-arm.md` | 比較基準の別 workspace の cooperative matrix の GEMM の腕の crate の所在・本リポの現状の事実・WGSL と詰め物（2/4）・device の経路と門の run の bin（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base d082bc1）（TASK-1010） |
| `docs/baseline-source-gemm-arm.md` | 比較基準の別 workspace の、実行時に照らす WGSL と Metal で直接流す GEMM の経路の所在・本リポの現状の事実・実行時に照らす WGSL の読み込みと起動の形（5/11）・2 つの device の経路（6/11）・門の run の device の試験（7/11）・pipeline の作成の間の記録の受け取り（8/11）・受け取ったテキストの言語版と束縛の番号の読み取り（9/11）・受け取ったテキストを Metal で直接流す経路（10/11）・門の run の device の試験（11/11）・完了の条件の確かめ（11/11）（TASK-1010） |
| `docs/baseline-mps-arm.md` | 比較基準の MPS の腕の所在と、本リポの現状の事実・セルの計画と入力の詰め替え（1/3）・MPS の呼び出しと device の要る試験（2/3）・完了の条件の確かめ（3/3）（TASK-1011） |
| `docs/baseline-passthrough-pipeline.md` | 比較基準の別 workspace の、passthrough と hal で pipeline を作る腕の所在と、本リポの現状の事実・passthrough と hal の pipeline の作成の橋（2/4）・pipeline の作成の device の要る試験（3/4）・完了の条件の確かめ（4/4）（TASK-1012） |
| `docs/parity-tool.md` | 結果の一致を確かめる共通の道具（TASK-24）の所在・振る舞い・対応するテスト・閾値と範囲の扱い・確かめ方・今の値の補い（base e416527） |
| `docs/pixel-parity-tool.md` | 画素の一致を確かめる共通の道具（TASK-26）の所在・振る舞い・対応するテスト・確かめ方 |
| `docs/parity-non-finite.md` | 有限でない値の規則（TASK-25）の所在・振る舞い・対応するテスト・確かめ方 |
| `docs/parity-signed-zero-topk.md` | ±0 の扱いと Top-k の規則（TASK-976）の所在と本リポの現状の事実・(1) の確かめ（2/6）・(2) の確かめ（3/6）・追加の入力の確かめ（4/6）・完了の条件の確かめ（6/6）・本リポでの反映の方針・今の値の補い（base 42731d8）・今の値の補い（base e416527） |
| `docs/cpu-ops-topk-order.md` | 部分 Top-k の並びの規則を出力に直に当てる試験の所在・並びの規則を出力に直に当てる試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 25d8dc2）・今の値の補い（base e416527）・今の値の補い（base 0f8b01c）・今の値の補い（base 2f35b9e）（TASK-2450） |
| `docs/cpu-ops-topk-simd-bytes.md` | 部分 Top-k の SIMD 版と scalar 版の出力の一致の試験の所在・SIMD 版と scalar 版の出力をバイトの列で比べる試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 25d8dc2）・今の値の補い（base e416527）・今の値の補い（base 0f8b01c）・今の値の補い（base 2f35b9e）（TASK-2452） |
| `docs/cpu-ops-topk-signed-zero.md` | 部分 Top-k の -0.0 の扱いの確かめの所在・scalar 版と SIMD 版に -0.0 の入力を当てる試験（1/4）・-0.0 を含む 5 ケースの入力とネイティブの参照（2/4）・照合の 20 行（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 0f8b01c）・今の値の補い（base 2f35b9e）（TASK-2451） |
| `docs/cpu-ops-topk-sentinel.md` | 部分 Top-k の番兵の確かめの所在・番兵が現れる入力の試験（1/2）・完了の条件の確かめ（2/2）（TASK-2453） |
| `docs/parity-element-rules.md` | T-1 の要素ごとの規則の確かめ（TASK-975）の所在と、本リポの現状の事実・完了の条件の確かめ（6/6）・今の値の補い（base 3e32680） |
| `docs/parity-fallback-compare.md` | 代わりの実行の結果の比べ方の所在・振る舞い・対応するテスト・本リポの現状の事実・完了の条件の確かめ（8/8）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 3e32680）（TASK-928） |
| `docs/gemm-test-inputs.md` | GEMM の試験の入力と参照・母数の表・累積の順の対照・門の run の枠・特殊値の 13 ケースを置いた入力（TASK-1014）・完了の条件の確かめ（6/6）（TASK-1005）の所在・振る舞い・対応するテスト・本リポの現状の事実・今の値の補い（base 3e32680） |
| `docs/gemm-perf.md` | 行列積の性能の run の 1 セルの枠の所在・環境変数・検査の順・計画と参照・子の起動・門の結果の照らし・記録・集計・g1・g2 の入口・g5・g7 の入口・確かめ方（TASK-1065） |
| `docs/gemm-perf-session.md` | 行列積の性能の回の流れ（副命令 `run`）と所要時間の見積もり（`estimate`）の引数・止まる理由・出すファイル・試験（TASK-1065） |
| `docs/parity-case-inputs.md` | 結果の一致の試験の共通の入力の所在・17 ケースの入力と参照の出力・追加の入力の振る舞い・対応するテスト・本リポの現状の事実・別 crate からの確かめ・完了の条件の確かめ（4/4）・今の値の補い（base e416527）・今の値の補い（base 0f8b01c）・今の値の補い（base 3e32680）・今の値の補い（base dd1a116）（TASK-977） |
| `docs/parity-numeric-inputs.md` | 数値の入力の表と CPU の参照の所在・表の並びと行の数・バイト列・参照と旗・試験（TASK-2150） |
| `docs/parity-fallback-inputs.md` | 代わりの実行の試験の入力と CPU の参照の所在・`f16-fma`・`subgroup-sum`・`atomic-add` の入力と CPU の参照の振る舞い・出力の形の規則の試験・対応するテスト・本リポの現状の事実・完了の条件の確かめ（6/6）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 3e32680）（TASK-929） |
| `docs/parity-small-matmul-inputs.md` | 小さな行列積の試験の入力と CPU の参照の所在（TASK-2172） |
| `docs/exec-skeleton-types.md` | 下-2 の公開の型の所在と、本リポの現状の事実・opt-in の印と経路・操作・理由の型（1/7）・経路の報告と結果の値の型（2/7）・列の渡し方の型（3/7）・下-2 の値と 7 つの入口（4/7）・opt-in の既定と呼び出しごとの上書きの試験（5/7）・理由の値の区別と f32 の非正規化数の項の試験（6/7）・完了の条件の確かめ（7/7）・今の値の補い（base c79863d）・今の値の補い（base 2f36d3d）・今の値の補い（base 48025c6）・今の値の補い（base c956c96）・今の値の補い（base 2373576）・今の値の補い（base 904126a）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 1dcd7241）（TASK-919）・device の形の 4 つの入口の補い（TASK-260） |
| `docs/exec-route-choice.md` | 下-2 の経路の選び方の所在と、本リポの現状の事実・判定を受ける経路の選び方（1/5）・経路の報告を返す `query_route`（2/5）・能力の値・印・判定の全組み合わせの試験（3/5）・模擬の能力の値での `query_route` と入口の一致の試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 48025c6）・今の値の補い（base 2373576）・今の値の補い（base 904126a）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 1dcd7241）（TASK-920）・device の形の 4 つの入口の補い（TASK-260） |
| `docs/exec-route-query-lost.md` | 下-2 の経路の問い合わせと、ロストした device の扱いの所在（TASK-920） |
| `docs/exec-fault-injection.md` | 下-2 の試験用の口の所在と、本リポの現状の事実・試験用の feature と `Native` を外す口（2/6）・f32 の非正規化数の判定を差し込む口（3/6）・3 つの口を公開のパスから使う試験と使い方（4/6）・build-profiles と wasm-verify の feature の組（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 1dcd7241）（TASK-921） |
| `docs/exec-length-check.md` | 下-2 の入口の長さの検査の所在と、本リポの現状の事実・入口の最初の長さの検査（1/4）・長さ 0 と出力の数 0 の入口経由の試験（2/4）・上限を差し替えた device とバイト数のあふれの入口経由の試験（3/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い（base 904126a）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）（TASK-924） |
| `docs/exec-denormal-judgment.md` | 下-2 の f32 の非正規化数の判定の所在と、本リポの現状の事実・判定と操作・経路ごとの保持（1/6）・報告の資料の記述の項（2/6）・拒否した呼び出しと経路の無い呼び出しで試しの実行を流さない試験（3/6）・試しの実行の失敗をそのまま返す試験（4/6）・組み合わせの表の呼び出しの回数と判定できない経路を外す試験（5/6）・完了の条件の確かめ（6/6）・段の表（今の値の補いは `docs/exec-denormal-judgment-current.md`）（TASK-925） |
| `docs/exec-denormal-judgment-current.md` | 下-2 の f32 の非正規化数の判定の今の値の補い（base dbbb5c0・515bb19・8e4b99b・1f51b26）（TASK-925） |
| `docs/native-probe.md` | f32 の小さな確かめを device で流す口（core の `run_f32_probe`）の所在・動き・試験・確かめ方・`Exec::probe` の配線（2/4）・Metal の device の要る試験（3/4）・完了の条件の確かめ（4/4）（TASK-1347）・CUDA の device の要る試験（TASK-1349）・CUDA の完了の条件の確かめ（TASK-1349） |
| `docs/exec-cpu-route.md` | 下-2 の CPU の経路の所在と、本リポの現状の事実・host の列の長さと要素数の照合（1/4）・CPU の経路の f16 の積和（2/4）・入力の組と CPU の参照との比べの試験（3/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い（base dbbb5c0）（TASK-930）・subgroup の総和の host の列の長さと出力の数の照合（1/6）・CPU の経路の subgroup の総和（2/6）・CPU の経路の f32 の総和の非正規化数の判定（3/6）・入力の組と CPU の参照との比べの試験（4/6）・出力の sha256 の行（5/6）・完了の条件の確かめ（6/6）・段の表・今の値の補い（base 515bb19）（TASK-931）・atomic の加算の host の列の長さと出力の数の照合（1/4）・CPU の経路の atomic の加算と非正規化数の判定（2/4）・入力の組と CPU の参照との比べと出力の sha256 の行（3/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い（base 8e4b99b）（TASK-932）・device の形の 4 つの入口の補い（TASK-260） |
| `docs/exec-device-cpu-route.md` | 下-2 の device の buffer の CPU の経路の所在・device の buffer の `f16_fma`（3/4）・device の buffer の `subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add`（4/4）・完了の条件の確かめ（4/4）・段の表（TASK-260） |
| `docs/exec-gpu-route.md` | 下-2 の GPU の経路の本体の所在・経路ごとの返し・失敗の返し方・試験（TASK-933）・経路の選び方と走らせる口の呼び出しの照合（TASK-934） |
| `docs/exec-no-route-ops.md` | 下-2 の計算の経路を持たない 2 つの入口・理由の値・報告の欄・試験の所在・公開の引数の型の走査・完了の条件の確かめ（TASK-927） |
| `docs/exec-three-entries.md` | 下-2 の共有・レイトレーシング・統合メモリの 3 つの入口・報告の欄・定数 `SEMANTICS_NOT_PRESERVABLE`・期待を変えた試験・完了の条件の確かめ（TASK-926） |
| `docs/exec-small-matmul.md` | 下-2 の小さな行列積の列の型・2 つの入口・長さの拒否・経路の選び方の所在（TASK-2171）・試験用の口で Native を外す指定（TASK-2173） |
| `docs/upper-exec-ops.md` | 上の層の下-2 の窓口の型の所在・作る関数・試験・確かめ方・完了の条件の確かめ（TASK-2398） |
| `docs/upper-completion-errors.md` | 上の層の完了の受け渡しの口の所在・動き・確かめ方（TASK-2397） |
| `docs/upper-instance.md` | 上の層の instance の窓口と操作の口・device の破棄の所在・関数ごとの動き・feature・試験・確かめ方・完了の条件の確かめ（TASK-2389） |
| `docs/upper-capability.md` | 上の層の能力・上限・情報の問合せの所在・関数ごとの動き・試験・名前での分岐の走査・確かめ方（TASK-2390） |
| `docs/upper-buffer.md` | 上の層のバッファの操作の所在・関数ごとの動き・feature・試験・確かめ方・完了の条件の確かめ（TASK-2391） |
| `docs/upper-recording-ports.md` | 上の層の追加の記録の口の名前と試験の名前（TASK-2394） |
| `docs/upper-util.md` | 上の層の util（値の切り上げ・格納形式の型・SPIR-V の語の列）の所在・動き・確かめ方（TASK-2401） |
| `docs/sha256-hash.md` | SHA-256 の関数（TASK-471）の所在・振る舞い・対応するテスト・確かめ方 |
| `docs/decision-table.md` | 決定表の純関数と型（TASK-141・TASK-143）の所在・公開名・対応するテスト・確かめ方 |
| `docs/decision-policy-mocks.md` | 決定表の出力を受ける 2 つの利用コードの模擬（TASK-219）の所在と、本リポの現状の事実・利用コードの模擬と device に触らない試験（1/3）・Metal の request の失敗と能力の問合せの結果を利用コードの模擬へ流す試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/artifact-input-types.md` | 成果物の受け付けに使う公開の型（TASK-470）の所在・現状の型・対応するテスト・確かめ方・完了の条件の確かめ（6/6） |
| `docs/spirv-words.md` | SPIR-V のバイト列から語の列を作る操作（TASK-1682）の所在と、本リポの現状の事実・現状の形（2/5・3/5）・試験（4/5）・完了の条件の確かめ（5/5） |
| `docs/cuda-tile-entries.md` | CUDA Tile の成果物の入口の有無の問合せ（TASK-1717）の所在と、返す値・試験・確かめ方 |
| `docs/contract-error-types.md` | 契約のエラー・完了状態の型（TASK-269）の所在と、本リポの現状の事実・現状の形（2/8〜7/8）・完了の条件の確かめ（8/8）・今の値の補い（base 3e32680）・今の値の補い（base 1dcd7241）・今の値の補い（base 4e35941a） |
| `docs/completion-cancelled.md` | 完了状態のキャンセルの値（TASK-1558）の所在・値の動き・対応するテスト・確かめ方、破棄での完了通知・ロストの理由・生成の失敗の試験、完了の条件の確かめ（6/6） |
| `docs/contract-device-types.md` | 契約の公開の型（TASK-136）の所在と、本リポの現状の事実・現状の形（2/6〜4/6）・確かめ（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base 25d8dc2）・背後実装をまたぐ device の識別子の源・今の値の補い（base 3e32680）・`Device::artifact_hooks`（TASK-492）・今の値の補い（base 31705608） |
| `docs/adapter-types.md` | adapter の選択・情報の型（TASK-1408） |
| `docs/instance-adapter.md` | instance と adapter の型と trait（TASK-2967） |
| `docs/instance-adapter-completion.md` | instance と adapter の型と trait（TASK-2967）の完了の条件の確かめ |
| `docs/contract-backend-set.md` | 背後実装の集合とビルドが持つ背後実装の問合せ（TASK-139）の所在と、本リポの現状の事実・完了の条件の確かめ（8/8） |
| `docs/instance-flags.md` | 背後実装の指定の対応の試験（TASK-1390）の所在・背後実装の指定の対応の試験（1/6）・確かめ方・段の表・instance の旗の型（2/6）・STRICT を立てたときの機能 ID の絞り（3/6）・旗の型の全組の試験（4/6）・旗の有無で絞りが変わる試験（5/6）・完了の条件の確かめ（6/6）・約束を満たせる旗の集合の問合せ（TASK-1393）・CUDA の device の約束を満たせる旗の集合（TASK-1393） |
| `docs/contract-device-stub-check.md` | スタブの実装の契約テストの所在と、本リポの現状の事実・形の設計（2/6）・実装（3/6）・テスト（4/6）・CI への組み込み（5/6）・確かめ（6/6）・契約テストの実装（7/8）・完了の条件の確かめ（8/8）・compute の口の契約テスト（9/9）・描画の口の契約テスト（10/10）・成果物の検査の口の契約テスト（11/11）・今の値の補い（base 6b35dd9）・今の値の補い（base 3e32680）・今の値の補い（base 371a82d）・今の値の補い（base eda0509）・今の値の補い（base 3cd4a0c）・今の値の補い（base dfe9a2c）（TASK-137） |
| `docs/stub-device.md` | 試験用の device（TASK-156）の所在と、本リポの現状の事実・現状の形（2/5）・試験（3/5）・段の表と、分けた 2 つの頁の索引 |
| `docs/stub-device-checks.md` | 試験用の device の公開 API の検査（4/5）・完了の条件の確かめ（5/5）（TASK-156） |
| `docs/stub-device-supplements.md` | 試験用の device の今の値の補い（TASK-156） |
| `docs/device-compute.md` | device から compute の口へ届く読み出し（TASK-2956）の所在と、本リポの現状の事実・現状の形（1/3）・Metal の上書き（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 6b35dd9）・今の値の補い（base d533488）・今の値の補い（base dd1a116）・今の値の補い（base 70ab958）・今の値の補い（base 2847d3c）・今の値の補い（base 36d319c8） |
| `docs/device-textures.md` | device からテクスチャを作る操作へ届く口（TASK-150）の所在と、本リポの現状の事実・現状の形（1/4）・試験用の device の答え（2/4）・到達の試験（3/4）・完了の条件の確かめ（4/4）・段の表・サンプラーを作る操作・今の値の補い（base 6b35dd9）・作る操作の行の能力の問合せ（1/2）・作る操作の行の鍵の完了の条件の確かめ（2/2）（TASK-150）・今の値の補い（base 70ab958） |
| `docs/render-target-handle.md` | 描画先の handle の型と照合の関数（TASK-375）の所在と、本リポの現状の事実・現状の形（1/4・2/4）・試験（3/4）・完了の条件の確かめ（4/4）・描画の操作越しの確かめ（5/5）・今の値の補い（base 6b35dd9） |
| `docs/graphics-types.md` | 描画の公開の型と操作の trait（TASK-837）の所在・現状の形（1/4）・device の口と試験用の device（2/4）・CI への組み込み（3/4）・型の試験（4/4）・完了の条件の確かめ（4/4）・段の表・今の値の補いの索引 |
| `docs/graphics-types-supplements.md` | 描画の公開の型の今の値の補い・描画パスの状態の操作の型の試験の補い・今の値の補い（base 2f36d3d）・今の値の補い（base 78c172a）・描画の記録先の破棄の hook（graphics-types.md から分けた） |
| `docs/render-pass-types.md` | 描画パスの状態の値の型と範囲つきの描画の範囲の型と検査（TASK-838）の所在と、記録の所在・描画パスの状態の値の型と範囲の型と検査（1/4）・描画パスの状態を設定する操作と試験用の device の返し（2/4）・外の crate からの試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 2f36d3d）・束縛の組と動的なオフセットを設定する操作 |
| `docs/primitive-state-types.md` | ラスタライズの状態の型と検査の関数（TASK-2221）の所在 |
| `docs/parity-raster-reference.md` | 点・線・三角形の塗る画素の CPU の参照の描画（TASK-2222）の所在・動き・受ける入力・確かめ方 |
| `docs/depth-stencil-state-types.md` | 深度・ステンシルの状態の型と検査の関数（TASK-2243）の所在 |
| `docs/multiview-types.md` | multiview の view のマスクの型（TASK-2203）の所在 |
| `docs/allocator-report-types.md` | `allocator_report` の型（TASK-1455）の所在 |
| `docs/transient-buffer.md` | 一時資源の確保 `MemoryOps::allocate_transient`（TASK-326）の所在・振る舞い・背後実装の返し・試験 |
| `docs/device-resource-report.md` | バッファの確保の数え上げと割り当ての報告（TASK-204）の所在・数え方・試験 |
| `docs/multisample-state-types.md` | マルチサンプルの状態の型と検査の関数（TASK-2231）の所在 |
| `docs/vertex-format-types.md` | 頂点形式の型と表（TASK-2210）の所在 |
| `docs/vertex-layout-types.md` | 頂点バッファの配置の型と検査の関数（TASK-2211）の所在 |
| `docs/parity-vertex-reference.md` | 頂点形式の値の CPU の参照（TASK-2212）の所在と確かめ |
| `docs/parity-multisample-reference.md` | マルチサンプルの書き込み・alpha to coverage の mask・解決の CPU の参照（TASK-2232）の所在と確かめ |
| `docs/parity-depth-stencil-reference.md` | 深度とステンシルの比較・操作・深度バイアスの CPU の参照（TASK-2244）の所在と確かめ |
| `docs/draw-gate.md` | 描画の比較の入力・正解の画像・記録の行（TASK-855）の所在・振る舞い・確かめ方と、記録の行を集めて合否を出す道具 |
| `docs/blend-state-types.md` | ブレンドの状態の型と検査の関数（TASK-2236）の所在 |
| `docs/render-pass-descriptor.md` | 描画パスの記述子の型（TASK-2251）の所在 |
| `docs/render-pipeline-descriptor.md` | 描画パイプラインの記述子の型と検査の関数（TASK-2260）の所在 |
| `docs/draw-ops-types.md` | mesh shader の描画の操作と試験用の device の返し（TASK-839）の所在と、記録の所在・mesh shader の描画の操作と試験用の device の返し（1/3）・外の crate からの試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 2f36d3d）・今の値の補い（base 801a89d） |
| `docs/render-debug-types.md` | 描画パスのデバッグ用のマーカーとグループの操作（TASK-840）の所在・名前の検査・開いたグループの数え・試験用の device の返し・問合せの添字の照らしと遮蔽の offset の計算・確かめ方・外の crate からの試験 |
| `docs/render-query-ops.md` | 描画パスの問合せの組の種類と添字の照らしと記録先の数え（TASK-840）の所在・種類と添字の照らし・記録先の数え・試験・確かめ方・タイムスタンプの書き込みとパイプライン統計の開始の操作・外の crate からの試験（7/8） |
| `docs/render-pipeline-binding-layout.md` | compute・描画のパイプラインからの配置の取り出し（TASK-778・TASK-840）の所在・返し・試験 |
| `docs/graphics-signature-check.md` | 描画の操作の引数と戻りの型を固定する試験（TASK-908）の所在と、本リポの現状の事実・署名の型の試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 2f36d3d） |
| `docs/offscreen-target-check.md` | 描画先の大きさとバイト数の純粋関数（TASK-374）の所在・振る舞い・対応するテスト・確かめ方・入力の検査（2/4）・境界の入力の試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 2f36d3d） |
| `docs/offscreen-limit-rejection.md` | 描画先の大きさの上限超過を拒む検査と試験の対応（TASK-1247）の所在・検査の順と比べる値・試験の対応・確かめ方・完了の条件の確かめ（2/2） |
| `docs/copy-target-check.md` | 描画先からバッファへの写しの書き込み先の検査（TASK-591）の所在・振る舞い・対応するテスト・確かめ方・境界の入力の全組の試験（2/2）・完了の条件の確かめ（2/2）・今の値の補い（base 2f36d3d） |
| `docs/surface-types.md` | 表示先の設定の大きさの検査と取得の結果の型（TASK-654）の所在・設定の大きさの検査（1/4）・取得の結果の型（2/4）・取得したテクスチャの型・境界の入力と対応の試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 2f36d3d）・今の値の補い（base 801a89d） |
| `docs/surface-mode-types.md` | 表示モードの型と一覧の作り方・解決（TASK-2320）の所在・表示モードの型と関数（1/6）・合成の方式の型と関数（2/6）・色空間の型と関数（3/6）・表示モードと合成の方式の全組の試験（4/6）・色空間の全組の試験（5/6）・公開 API の検査と完了の条件の確かめ（6/6） |
| `docs/surface-config-types.md` | 表示装置の HDR 情報・提示の時刻・表示先の能力と設定の型（TASK-2321）の所在・HDR 情報の型（1/5）・提示の時刻の型（1/5）・表示先の能力と設定の型（2/5）・照らしの関数（2/5）・公開テスト（3/5）・公開 API の検査と確かめ（4/5） |
| `docs/surface-handles.md` | 表示先の作成元と表示先の型（TASK-654）の所在・型の関係・表示先の操作と失敗の値・誤りの値・落ちる順・対応するテスト・確かめ方 |
| `docs/contract-memory-types.md` | バッファ・メモリ操作の公開の型（TASK-308）の所在と、本リポの現状の事実・現状の形（2/6）・試験（3/6）・試験（4/6）・試験（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base 25d8dc2）・今の値の補い（base 3e32680） |
| `docs/contract-binding-types.md` | 束縛の宣言・束縛の組・配置・パイプラインの配置の公開の型（TASK-419）と作る操作の口（TASK-152）の所在と、本リポの現状の事実・対応するテスト・確かめ方 |
| `docs/binding-array-layout.md` | 束縛の能力の鍵と、配列の配置の型・検査（TASK-2004）の所在と、本リポの現状の事実・対応するテスト・確かめ方 |
| `docs/binding-type-check.md` | 束縛の種類の型（TASK-1999）の所在と、本リポの現状の事実・対応するテスト・確かめ方 |
| `docs/bind-group-buffer-check.md` | 束縛の組の項目を配置・バッファの長さ・上限に照らす関数（TASK-2001。上限を受けない版は TASK-152）の所在と、本リポの現状の事実・対応するテスト・確かめ方 |
| `docs/binding-layout-limits-check.md` | 束縛の配置の宣言を上限に、動的なオフセットを整列とバッファの長さに照らす関数（TASK-2002）の所在と、本リポの現状の事実・対応するテスト・確かめ方 |
| `docs/binding-pipeline-layout-check.md` | 束縛の番号の重なり・immediate の大きさ・束縛の組の配置の互換を照らす関数（TASK-2003）の所在と、本リポの現状の事実・対応するテスト・確かめ方 |
| `docs/contract-compute-types.md` | compute の dispatch に渡す公開の型と簡易版 dispatch の既定の本体（TASK-769）の所在と、本リポの現状の事実・対応するテスト・確かめ方・今の値の補い（base dd1a116）・今の値の補い（base 70ab958）・今の値の補い（base 2847d3c）・今の値の補い（base c9eef53） |
| `docs/checked-bindings.md` | 引数の宣言の照らしを通ったパイプライン・束縛・定数の組の型 `CheckedBindings`（TASK-428）の所在・動き・試験・確かめ方 |
| `docs/dispatch-prechecked-default.md` | 引数の宣言を 1 回照らして組を返す `check_bindings` と、その組で記録する `dispatch_prechecked` の既定の本体・包む型の転送・試験・確かめ方（TASK-569） |
| `docs/compile-diagnostics.md` | コンパイルの診断の型と診断の一覧を返す操作の口（TASK-504）の所在・型・操作の口と既定の本体・確かめ方・Metal の説明文からの診断と上書き（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・CUDA の NVRTC のログの解析（TASK-541 の 1/4）・CUDA の `compile_diagnostics` の上書き（TASK-541 の 2/4）・CUDA の device の要る試験（TASK-541 の 3/4）・完了の条件の確かめ（TASK-541 の 4/4） |
| `docs/pipeline-compile-info.md` | パイプラインのコンパイル結果の情報の型・鍵と、取得の操作の口の所在・既定の本体・確かめ方（TASK-1688） |
| `docs/wgsl-syntax.md` | WGSL のソースの解析（TASK-1617）の所在と、本リポの現状の事実・feature と位置の型（2/12）・字句解析（3/12）・宣言・属性・指示（4/12）・型と式（5/12）・文・診断・入口（6/12）・字句解析の入力ごとの試験（7/12）・宣言・属性・指示の受理の試験（8/12）・型・式・文の受理の試験（9/12）・構文の誤りの試験（10/12）・契約の crate の feature 越しの試験（11/12）・完了の条件の確かめ（12/12）・段の表 |
| `docs/wgsl-extensions.md` | WGSL の `enable` の名前と機能の鍵の表・`requires` の名前の集合（TASK-1623）の所在 |
| `docs/wgsl-builtin-functions.md` | WGSL の受理表の共有の型（数値型・アクセス・アドレス空間）と `enable` の名前の集合（TASK-1624）の所在 |
| `docs/wgsl-declarations.md` | WGSL の宣言の型・アドレス空間・テクスチャ型の受理の判定（TASK-1625）の所在 |
| `docs/wgsl-semantics.md` | WGSL の意味の検査と定数の値と鍵の型（TASK-1618）の所在 |
| `docs/wgsl-validation.md` | WGSL の検証（TASK-1619）の所在 |
| `docs/wgsl-entry-point.md` | WGSL の compute の入口点の解決（TASK-1622）の所在 |
| `docs/wgsl-render-entry-point.md` | WGSL の描画の入口点の解決（TASK-1734）の所在 |
| `docs/wgsl-stage-interface.md` | WGSL の前段の出力とフラグメントの入力の突き合わせ（TASK-1737）の所在 |
| `docs/wgsl-validated-render-stage.md` | 検証を通った描画の WGSL の入口点の型（TASK-2975）の所在 |
| `docs/wgsl-compile-diagnostics.md` | WGSL の診断の一覧（TASK-1621）の所在 |
| `docs/compute-encoder-lifetime-check.md` | compute の記録先の借用の寿命と定数の渡し方の試験（TASK-772）の所在と、本リポの現状の事実・記録先の型と借用の試験（1/3）・定数を dispatch ごとに渡す形の試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 2f36d3d） |
| `docs/contract-submit-types.md` | 投入まわりの公開の型と `CommandQueue`（TASK-588）の所在と、本リポの現状の事実・対応するテスト・確かめ方 |
| `docs/contract-interop-types.md` | 相互運用の公開の型と `ExternalInterop`（TASK-717）の所在と、本リポの現状の事実・対応するテスト・確かめ方 |
| `docs/interop-rejection-counting.md` | 同一 GPU の拒否の後の共有の操作の計数（TASK-753）の所在と、本リポの現状の事実・試験（1/3）・試験（2/3）・確かめ方・完了の条件の確かめ（3/3） |
| `docs/interop-flow-check.md` | 外部メモリと完了の合図を別の device へ渡して描く 4 段の試験（TASK-991）の所在と、本リポの現状の事実・所在・4 段の試験（1/4）・例外 API の走査（2/4）・確かめ方・完了の条件の確かめ（4/4） |
| `docs/contract-buffer-query.md` | バッファの大きさ・用途の問合せ（TASK-310）の所在と、本リポの現状の事実・現状の形（2/6・3/6）・試験（4/6）・方針の整理（5/6）・完了の条件の確かめ（6/6） |
| `docs/contract-fault-injection.md` | 故障の差し込みの部品（TASK-271）の所在と、本リポの現状の事実・現状の形（2/8〜6/8）・試験（7/8）・能力の問合せの値の差し替え（TASK-921 の 1/6）・分けた 2 つの頁の索引 |
| `docs/contract-fault-injection-usage.md` | 故障の差し込みの使い分けの手順（8/8）・完了の条件の確かめ（8/8）・背後実装ごとの `fault_hooks`・provider の request の呼び出しの数（TASK-271） |
| `docs/contract-fault-injection-supplements.md` | 故障の差し込みの部品の今の値の補い（TASK-271） |
| `docs/failure-class-contract-test.md` | 失敗の種類を戻り値だけで区別する共通の契約テスト（TASK-272）の所在と、本リポの現状の事実・対応する試験・完了の条件の確かめ |
| `docs/validation-intake.md` | 検証レイヤーの不正の受け口と失敗の種類の入口（TASK-554）の所在と、本リポの現状の事実・現状の形・段の表・確かめ方 |
| `docs/validation-layer.md` | device を包む検証の層の型と feature `api-validation` の所在と、本リポの現状の事実・試験・確かめ方（TASK-1563） |
| `docs/pipeline-shader-validation.md` | パイプラインごとのシェーダーの検証の指定の所在・口と値・鍵・背後実装ごとの返し・報告のあった投入の返し・試験・確かめ方・完了の条件の確かめ（6/6）（TASK-1570）・種類ごとの報告を調べる試験（TASK-1571） |
| `docs/pipeline-replace.md` | 作成済みのパイプラインの中身の差し替えの所在・口と鍵・背後実装の返し・包む型・Metal・Vulkan・CUDA の差し替えの順・成果物の台帳（TASK-1771・TASK-1772・TASK-1773・TASK-1774） |
| `docs/pipeline-replace-tests.md` | 作成済みのパイプラインの中身の差し替えの試験・確かめ方（TASK-1771・TASK-1772・TASK-1773・TASK-1774） |
| `docs/pipeline-shader-validation-cost.md` | シェーダーの検証の有無で GPU の時間とパイプラインを作る時間を測る試験と、結果を記録にして比べる道具の所在・測る組・守り・出力・記録・比べ・確かめ方（TASK-1571） |
| `docs/cuda-machine-code-record.md` | CUDA の機械語の記録を作る道具の所在・作り方のファイル・流し方・記録の欄・止める条件・結び付けと比べ・数の読み方（TASK-2972） |
| `docs/device-lost-notify.md` | ロストの通知先の関数の型を native と wasm32 で確かめる試験（TASK-138）の所在と、本リポの現状の事実・確かめ方 |
| `docs/error-scope.md` | 捕捉されなかったエラーの口とエラーの範囲（TASK-140）の所在と、本リポの現状の事実・捕捉されなかったエラーの口と保持（1/5）・範囲の開始と終了（2/5）・故障の差し込みの見本への配線と配送の順（3/5）・共通の crate と契約の crate の項目ごとの試験（4/5）・完了の条件の確かめ（5/5） |
| `docs/error-scope-capture.md` | エラーの値から範囲の種類を引く関数と範囲が数えた件数の読み出し・種類ごとの捕捉の試験・入れ子と件数の試験・完了の条件の確かめ（TASK-1450）の所在と、本リポの現状の事実 |
| `docs/error-scope-device.md` | `Device` から範囲と口の部品へ届く読み出し `errors` の所在と、device を包む型と、本リポの現状の事実と、完了の条件の確かめ（TASK-140） |
| `docs/out-of-bounds-access.md` | 範囲外のアクセスの保証の鍵と階の型・有効な階・要求の照らし・公開のパスからの試験・要求の照らしと結果の保証の試験・完了の条件の確かめの出力（TASK-1586）・Vulkan の背後実装が有効にする守りと鍵の値（TASK-1587）・Metal の背後実装の鍵の値と束縛の前のアクセスの試験（TASK-1590）・CUDA の背後実装の鍵の値（TASK-1591）の所在と、本リポの現状の事実 |
| `docs/queue-assignment.md` | 列の割り当て方針と本数の上限の型・鍵を選ぶ関数・下位の数と余りを求める関数・公開のパスからの試験（TASK-1880）の所在と、本リポの現状の事実・完了の条件の確かめ（2/2） |
| `docs/compute-extension-capability.md` | compute の拡張の能力の鍵・語彙の型・device の値の型・パイプラインに依る値と組の問合せ・鍵と行の返りの試験・値と組の問合せの試験・必須のメソッドの形の試験・完了の条件の確かめの出力（TASK-2041）の所在と、本リポの現状の事実 |
| `docs/launch-attributes.md` | 起動に付ける属性の組・属性を付けた記録・共有メモリの上限を宣言する作成（TASK-2066）の所在と、本リポの現状の事実・断りの値と順・背後実装の返し・確かめ方 |
| `docs/texture-extension-capability.md` | テクスチャまわりの拡張の能力の鍵（TASK-1950）の所在と、本リポの現状の事実 |
| `docs/entry-gate.md` | 操作の入口の有無の照らしと、確かめの結果の問合せの値への写しと次元と範囲の形の検査と検査の順を 1 つにした入口の関数・非対応の入口の試験・取得の失敗の試験・形の不一致の試験・完了の条件の確かめ（TASK-2740・TASK-2741）の所在と、本リポの現状の事実 |
| `docs/launch-failure-mark.md` | 失敗した起動の印の表（TASK-1576）の所在と、本リポの現状の事実 |
| `docs/diagnostic-message.md` | 診断メッセージの型と重大度と種類の写し・診断の口と既定の保持と配送の部品・破棄の件数の報告・公開のパスからの試験・完了の条件の確かめの出力（TASK-1562）の所在と、本リポの現状の事実 |
| `docs/shader-log-request.md` | シェーダーのログの受け取りの指定（TASK-1567）の所在・記述子の欄・device の要求・試験・確かめ方 |
| `docs/shader-log-capability.md` | シェーダーの中から出したログを受け取れるかを問う能力の鍵と CUDA の値（TASK-1569）の所在・値・失敗のログの観察・試験・確かめ方 |
| `docs/contract-limits-table.md` | 能力の問合せの上限の表（TASK-157）の所在と、本リポの現状の事実・現状の形・対応するテスト・確かめ方・完了の条件の確かめ・今の値の補い（base 48025c6） |
| `docs/capability-query-rules.md` | 能力の問合せの共通の規則（TASK-273）の所在と、本リポの現状の事実・現状の形（2/6〜5/6）・完了の条件の確かめ（6/6）・分けた頁の索引 |
| `docs/capability-query-rules-supplements.md` | 能力の問合せの共通の規則の今の値の補い（base 48025c6・3e32680・1417dc5・1dcd7241）（TASK-273） |
| `docs/device-custom-ports.md` | 利用者が実装した device を具体型へ戻す口（TASK-2929）の所在と動き・試験・custom の 3 つの行の能力の問合せの鍵と値と共通の検査（2/6）・Metal の返し（3/6）・Metal の device の要る試験（4/6）・公開の口だけから呼ぶ契約テスト（5/6）・完了の条件の確かめ（6/6）・instance と adapter を具体型へ戻す口（追加の 1/3）・instance と adapter の 4 つの鍵と Metal の返し（追加の 2/3） |
| `docs/render-custom-ports.md` | 描画パイプラインと描画パスを利用者の具体型へ戻す行の能力の問合せ（TASK-867）の所在と動き・鍵と値と共通の検査と試験用の device の返し（1/4）・Metal の返しと device に触れない試験（2/4）・Metal の device の要る試験（3/4）・公開の口だけから呼ぶ契約テスト（3/4）・完了の条件の確かめ（4/4） |
| `docs/binding-custom-ports.md` | 束縛の組・束縛の組の配置・パイプラインの配置を利用者の具体型へ戻す行の能力の問合せ（TASK-430）の所在・鍵と値と共通の検査・背後実装ごとの返しと試験 |
| `docs/capability-native-ports.md` | ネイティブの物を受け渡す 5 つの行の能力の問合せ（TASK-198）の所在と動き・鍵と値と共通の検査と試験用の device の返し（1/7） |
| `docs/metal-native-handles.md` | Metal の背後実装の feature native-handles とネイティブの物を受け渡す 5 つの行の問合せの値（TASK-198）の所在と動き・feature と Metal の返し（2/7）・device のネイティブの物の取り出し（3/7）・ネイティブのテクスチャの取り込み（4/7）・ネイティブのバッファの取り込み（5/7）・device の要る試験（6/7）・完了の条件の確かめ（7/7） |
| `docs/capability-webgpu-ports.md` | WebGPU の口に当たる能力の問合せの行（TASK-155）の所在と現状の事実・Metal の背後実装の返し（1/5）・Vulkan の背後実装の返し（2/5）・CUDA の背後実装の返し（3/5）・完了の条件の確かめ（5/5） |
| `docs/capability-query-list.md` | 能力の一覧の問合せと Metal の背後実装の一覧・形式単位・表示先の鍵・上限（TASK-179）の所在と、本リポの現状の事実・鍵の一覧の識別と一覧の問合せ（1/4）・Metal の表示先の鍵の行（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base ebafd36d）・今の値の補い（base ac9dec9b）・今の値の補い（base f43f41b6）・今の値の補い（base c11c5493） |
| `docs/capability-requirements.md` | 能力の要求の宣言・パイプラインが持つ要求・要求を照らす共通の関数（TASK-2961）の所在と、本リポの現状の事実・要求の型と共通の関数（1/4）・パイプラインが持つ要求と compute の口（2/4）・描画のパイプラインの要求と描画の口（3/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い（base afd723c）・今の値の補い（base 8da468ea） |
| `docs/device-descriptor.md` | device の記述子（TASK-1422）の所在と、本リポの現状の事実・記述子の型と値の検査（1/5）・申告を能力の問合せに当てる検査（2/5）・呼び出しの記録の書き出し（3/5）・操作の記録（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base c0bb6723） |
| `docs/memory-placement.md` | バッファの置き場の口（TASK-1814）の所在と、本リポの現状の事実・値と記述子・能力の鍵・操作・Metal の確保と読み戻しの待ち・試験 |
| `docs/memory-heap.md` | 明示のヒープと大きさの問合せの口（TASK-1817）の所在と、本リポの現状の事実・型・能力の鍵・操作・実装ごとの返し・Metal の背後実装・試験 |
| `docs/memory-residency.md` | メモリの常駐の口（TASK-1826）の所在と、本リポの現状の事実・鍵・記述子の欄・操作・試験 |
| `docs/debug-labels.md` | 記録先の名前（TASK-1918）の所在と、本リポの現状の事実・操作・包む型の転送・鍵・Metal の動き・ほかの背後実装・捕捉・試験・確かめ方 |
| `docs/capture-types.md` | 投入の捕捉の操作と値（TASK-1918）の所在と、本リポの現状の事実・操作・型・包む型の転送・鍵・Metal の動き・試験・確かめ方 |
| `docs/texture-format-types.md` | テクスチャの形式の型（TASK-1312）の所在と、本リポの現状の事実・現状の形（2/6）・CI への組み込み（3/6）・試験（4/6・5/6）・完了の条件の確かめ（6/6）・既存の 2 型からの変換（7/8）・完了の条件の確かめ（8/8）・今の値の補い（base 2f36d3d） |
| `docs/texture-types.md` | テクスチャの値・記述子・handle の型の所在と、本リポの現状の事実・現状の形（1/6・2/6・3/6）・試験（4/6）・CI への組み込み（5/6）・完了の条件の確かめ（6/6）（TASK-371）・理論上の大きさ（TASK-1949） |
| `docs/texture-descriptor-check.md` | テクスチャの作成の記述子の検査の所在と、本リポの現状の事実・現状の振る舞い（1/6）・形式と次元の組・mip の段数（2/6）・一時的な描画先・マルチサンプル・view_formats（3/6）・操作の時点の用途と view の形式（4/6）・対応するテスト・項目ごとの受理と拒否の入力の試験（5/6）・確かめ方・完了の条件の確かめ（6/6）・作成の能力の検査（7/10）・描画先の鍵・形式の用途・view_formats（8/10）・作成の能力の検査の項目ごとの試験（9/10）・完了の条件の確かめ（10/10）・段の表（TASK-1942） |
| `docs/transient-attachment-check.md` | 一時的な描画先を描画パスに置くときの検査（TASK-1942）の所在と、照らす順・返し・試験の一覧・確かめの結果（12/12） |
| `docs/storage-texture-access.md` | storage texture のアクセスの型と束縛の検査の所在・アクセスの型（1/4）・束縛の用途とシェーダーとの照合（2/4）・項目ごとの受理と拒否の入力の試験（3/4）・完了の条件の確かめ（4/4）・アクセスと形式の能力の照らし（5/6）・dispatch の中の範囲の重なりの検査（6/6）（TASK-1944） |
| `docs/texture-view-destroy-copy.md` | テクスチャのコピーの指定の型・view の型・描画先の破棄の操作・テクスチャと view の破棄の操作の所在・コピーの転送元・転送先の指定の型（1/5）・view の型と元のテクスチャの問い合わせ（2/5）・描画先の破棄の操作と試験用の device の描画先の表（3/5）・項目ごとの共通の試験（4/5）・完了の条件の確かめ（5/5）・テクスチャと view の破棄の操作・今の値の補い（base 6b35dd9）・view を作る操作（TASK-372） |
| `docs/texture-view-descriptor.md` | view の記述子・次元・aspect の型の所在・型（2/6）・解決と検査（3/6）・既定の解決と引数の拒否の試験（4/6）・能力の不足と順の試験（5/6）・完了の条件の確かめ（6/6）（TASK-1943） |
| `docs/metal-texture-view.md` | Metal の背後実装のテクスチャの view を作る操作の、引数を照らす順と返す値（TASK-386） |
| `docs/external-texture-descriptor.md` | 外部テクスチャの記述子の型と検査の所在・型と検査（2/4）（TASK-1946）・型と作る・破棄する操作（TASK-373） |
| `docs/sampler-types.md` | サンプラーの記述子の型の所在・値の型（1/4）・記述子と handle（2/4）・外の crate からの試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 6b35dd9）・比較関数の型と記述子の比較関数の欄（5/7）・比較関数の外の crate からの試験（6/7）・完了の条件の確かめ（7/7）（TASK-373）・今の値の補い（base 70ab958） |
| `docs/sampler-descriptor-check.md` | サンプラーの記述子の検査と検査を通った値の型の所在（TASK-1945） |
| `docs/texture-copy-check.md` | 形式の面ごとのブロックのバイト数（2/6）・配置の型と検査の関数（3/6）・面ごとのブロックのバイト数の試験（4/6）・コピーの検査の試験（5/6）・完了の条件の確かめ（6/6）の所在（TASK-1947） |
| `docs/texture-format-keys.md` | テクスチャの形式の問合せの鍵の一覧と行の表の所在と、本リポの現状の事実・現状の形（1/4）・書き出しと一覧との突き合わせの検査（2/4）・CI への組み込み（3/4）・完了の条件の確かめ（4/4）（TASK-1313） |
| `docs/feature-keys.md` | 機能の問合せの鍵の一覧と能力の表の枠の所在と、本リポの現状の事実・現状の形（1/6）・能力の表の行の型と引き方（2/6）・表の網羅の検査の道具と差分の台帳（3/6）・鍵の一覧と表の枠の試験（4/6）・機能一覧との突き合わせの検査と CI への組み込み（5/6）・完了の条件の確かめ（6/6）（TASK-1114） |
| `docs/capability-extension-keys.md` | 能力の拡張の鍵の定数と一覧の所在と、一覧の名前と長さ・確かめ方（2/8）・表を返す問合せの型（3/8）・表を返す問合せの操作と検査の関数（4/8）・鍵の一覧と行の無い鍵の公開テスト（5/8）・表の組み立ての規則の公開テスト（6/8）・表を返す問合せの公開テスト（7/8）・完了の条件の確かめ（8/8）（TASK-2496） |
| `docs/surface-extension-keys.md` | 表示の拡張の能力の鍵の一覧と、鍵ごとの問合せの答えを決める関数の所在・確かめ方（TASK-2356） |
| `docs/limit-downlevel-keys.md` | 上限と downlevel の問合せの鍵の定数と一覧の所在と、本リポの現状の事実・現状の形（1/5）・値の鍵（2/5）・鍵の一覧と表の枠の試験（3/5）・機能一覧との突き合わせの検査（4/5）・完了の条件の確かめ（5/5）（TASK-1362） |
| `docs/limit-value-keys.md` | 値を返す鍵と段階を返す鍵の定数と一覧の所在と、一覧の名前と長さ・確かめ方（2/8）・上限の値の型（3/8）・段階と値の組の型（4/8）・値の鍵の一覧と表の枠の試験（5/8）・段階の鍵の一覧と行の無い鍵の試験（6/8）・段階と値の組の規則の試験（7/8）・完了の条件の確かめ（8/8）・値の鍵の追加（9/13）・値の問合せの操作と包む型（10/13）・値の問合せの試験（11/13・12/13）・完了の条件の確かめ（13/13）（TASK-2543）・配列の配置の制約の鍵と値の形（TASK-2914） |
| `docs/texture-format-query-contract.md` | テクスチャの形式の問合せの契約テストの所在と、本リポの現状の事実・現状の形（1/4）・試験用の device の形式の鍵の行（2/4）・契約テスト（3/4）・完了の条件の確かめ（4/4）（TASK-1314）・今の値の補い（base 70ab958）・作成の結果との一致の検査と完了の条件の確かめ（TASK-1948） |
| `docs/texture-format-features.md` | 形式ごとの能力の値の型と問合せの所在と、本リポの現状の事実・型と組み立ての規則（1/4）・能力の問合せの口の操作（2/4）・形式の鍵ごとの値と非対応の device の試験（3/4）・公開 API の検査の走査と完了の条件の確かめ（4/4）（TASK-2566） |
| `docs/complex-types.md` | 複素数の値の型・並び・ホストのバイト列との変換の所在（TASK-2742）・値の型と並び（1/6）・用途の区分の名前と符号反転・共役・取り出しと組み立ての参照（2/6）・比較と加減乗除・絶対値の参照（3/6）・書いて読み戻した値と取り出しの一致の試験（4/6）・比較と数学の演算の試験（5/6）・公開 API の検査と完了の条件の確かめ（6/6）・段の表 |
| `docs/matrix-types.md` | 行列とベクトルの記述子・範囲の検査・写しの操作の所在（TASK-2754）・記述子・写しの検査・写しの操作と一時の値・試験・確かめ方 |
| `docs/indirect-args-types.md` | 間接実行の引数の型（TASK-1878）の所在と、本リポの現状の事実・現状の形（2/6・3/6）・試験（4/6・5/6）・完了の条件の確かめ（6/6）・今の値の補い（base dd1a116）・今の値の補い（base 70ab958） |
| `docs/dispatch-indirect.md` | グループの数をバッファから読む dispatch の操作（TASK-807・TASK-777）の所在・引数・既定の本体・包む型の転送・Metal の動き・CUDA の動き・試験・確かめ方・Metal の確かめ |
| `docs/launch-check-dry-run.md` | compute の起動の前の照らしの関数・dry run の入口・compute の指定の型・指定を受ける操作・総スレッド数の dispatch と最大スレッド数の問合せの口（TASK-2040）の所在と、本リポの現状の事実・対応するテスト・確かめ方 |
| `docs/query-check.md` | 問合せの結果の配置と問合せの組・解決先の検査（TASK-1877）の所在と、本リポの現状の事実・現状の形（1/5）・現状の形（2/5）・対応するテスト・確かめ方・結果の配置と個数の上限の試験（3/5）・解決先の整列・範囲・長さの試験（4/5）・完了の条件の確かめ（5/5）・種類ごとの大きさと指定の照らし・段の表 |
| `docs/query-set-types.md` | 問合せの組の型・操作の口・確かめた解決先の台帳（TASK-609）の所在・型の動き・台帳・試験用の device の動き・試験 |
| `docs/ray-tracing-types.md` | 加速構造の型（TASK-684）の所在・型の動き・試験・確かめ方・完了の条件の確かめ（8/8） |
| `docs/ray-tracing-descriptors.md` | 加速構造の記述と検査（TASK-2085）の所在・型の動き・検査・試験・確かめ方・完了の条件の確かめ（6/6） |
| `docs/ray-tracing-stub.md` | 加速構造の作成と非対応の返しを模擬するスタブ（TASK-685）の所在・動き・試験・確かめ方・完了の条件の確かめ（6/6） |
| `docs/native-kernel-port.md` | N・G のカーネルを走らせる口の型と `Device::native_kernels`・試験用の device の答え（TASK-933）の所在・型の動き・試験・確かめ方・出力の見方 |
| `docs/bundled-kernel-review.md` | 同梱のカーネルを足す・変えるときにレビューで照らす点（TASK-2968）の対象・範囲・終わること・束縛・要る機能・照らした結果の書き方・確かめ方 |
| `docs/metal-native-kernels.md` | Metal の N・G のカーネル 8 入口と投入（TASK-933）の所在・束縛・動き・確かめ方・出力の形の試験（4/5）・完了の条件の確かめ（5/5）・照らした結果（8 入口） |
| `docs/artifact-cache-check.md` | 成果物キャッシュの照合（TASK-483）の所在と、本リポの現状の事実・現状の形（2/8〜4/8）・試験（5/8・6/8）・確かめ（7/8）・完了の条件の確かめ（8/8）・今の値の補い（base 3e32680）・利用者が与える保存・読み込みの口・完了の条件の確かめ（TASK-1701 の 3/3） |
| `docs/pipeline-cache-name.md` | device の識別の値の型とキャッシュの保存先の名前を作る関数（TASK-1683）の所在・動き・対応する試験・確かめ方 |
| `docs/pipeline-cache-object.md` | パイプラインのキャッシュの入れ物と操作・バイト列の封筒と断る理由の型（TASK-506）の所在・動き・封筒の並び・試験 |
| `docs/pipeline-cache-capability-keys.md` | パイプラインの作成とキャッシュまわりの能力の 4 つの鍵と CUDA の値（TASK-1705）の所在・鍵・値・試験・確かめ方 |
| `docs/pipeline-cache-key.md` | 成果物のキャッシュキーの口（TASK-501）の所在と、本リポの現状の事実・キャッシュキーの口の既定（1/4）・Metal のキャッシュキー（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4） |
| `docs/pipeline-input-kinds.md` | パイプライン生成の入力の種類の型・受け付ける種類の集合・背後実装ごとの表・関門・device の問合せ（TASK-1706）の所在と、表の値・関門の返し・確かめ方・完了の条件の確かめ（4/4） |
| `docs/shader-runtime-checks.md` | 実行時の検査の指定と選択つきの WGSL の入力（TASK-1684）の所在と、本リポの現状の事実・型と作成の答え（1/2）・完了の条件の確かめ（2/2） |
| `docs/pipeline-build-job.md` | パイプラインの作成の仕事・取り消しの口・結果の型（TASK-1708）の所在と、`run` の順・確かめ方・完了の条件の確かめ |
| `docs/dispatch-operand-check.md` | 引数の宣言の C4〜C8 を判定する純粋関数（TASK-421・TASK-423）の所在・現状の振る舞い・対応するテスト・確かめ方・完了の条件の確かめ（4/4）・現状と前提の確認（1/4）・C4 の容量不明・offset の試験（2/4）・alignment 0 の C5 の試験（3/4）・完了の条件の確かめ（4/4）（TASK-425） |
| `docs/dispatch-operand-check-c7.md` | 引数の宣言の C7 の記録と契約のエラー型への置き換え。C7 の実装（1/2）・統合テストと完了の条件の確かめ（2/2）（TASK-2952）・定数の C7 の試験（1/2）・完了の条件の確かめ（2/2）（TASK-424）・契約のエラー型への置き換え（1/2）・完了の条件の確かめ（2/2）（TASK-2951）・C7 の定数の文言と alignment の値の試験（TASK-476） |
| `docs/declared-operand-check.md` | 引数の宣言の C1・C3 を判定する純粋関数（TASK-420）の所在・現状の振る舞い（1/4）・C1 の件数の試験（2/4）・C3 の次元数の試験（3/4）・完了の条件の確かめ（4/4） |
| `docs/operand-check-composition.md` | 引数の宣言の C1・C3 と C4〜C8 を続けて判定する純粋関数（TASK-426）の所在・所在と現状の振る舞い（1/6）・直接の呼び出しの試験（2/6）・検査が通る 6 通りの入力の試験（3/6）・同じ slot の宣言が複数あるときの C4（4/6）・複数の違反の順と重複した宣言の試験（5/6）・完了の条件の確かめ（6/6）・C8 の中の順と、束縛と定数の C7 が同時の入力の試験（TASK-478） |
| `docs/compute-operand-check-record.md` | 引数の宣言の C1〜C8 の外の crate からの試験と入力の対応（TASK-771）の所在・入力と試験の対応（4/6）・完了の条件の確かめ（6/6） |
| `docs/operand-more-side-check.md` | 引数の宣言の C1・C3・C6 の多い側の入力と試験の対応（TASK-475）の所在・入力と試験の対応（1/2）・完了の条件の確かめ（2/2） |
| `docs/dispatch-checked-default.md` | 投入の前の検査の既定の本体と上限を返す必須のメソッド `CommandQueue::max_buffer_bytes`（TASK-569）の所在・上限を返す必須のメソッド（1/6）・既定の本体（2/6）・容量と上限の拒否の試験（3/6）・検査の順と受け渡しの試験（4/6）・試験用の device の queue の試験（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base f433877） |
| `docs/dispatch-check-inputs.md` | dispatch の検査の入力の組と入力から契約の型の値を作る関数（TASK-2944）の所在・入力の組と当たる検査（1/2）・完了の条件の確かめ（2/2） |
| `docs/buffer-range-check.md` | バッファの引数検査の純粋関数（TASK-309 の 1/4）の所在・現状の振る舞い・対応するテスト・確かめ方・境界の入力の試験（2/4）・拒否のときの内容の不変の試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 3e32680） |
| `docs/buffer-usage-check.md` | 用途の 12 値の対応表と用途と操作の対応の検査（TASK-1796）の所在・現状の振る舞い・対応するテスト・確かめ方・今の値の補い（base 2847d3c） |
| `docs/buffer-size-usage-query.md` | バッファの大きさ・用途の問合せ（TASK-310）の所在と、本リポの現状の事実・今の値の補い（base 3e32680） |
| `docs/residency-ledger.md` | 常駐の集合の帳簿（TASK-1824）の所在と、本リポの現状の事実・操作の判定 |
| `docs/metal-shader-log.md` | Metal のシェーダーのログ（TASK-1567）の所在・写し・受け皿の表・試験・確かめ方 |
| `docs/metal-residency.md` | Metal の常駐の集合と合計の上限（TASK-1824）の所在と、本リポの現状の事実・操作の返す値・投入に付ける集合・問合せの答え・試験・確かめ（8/8） |
| `docs/buffer-slice.md` | バッファの部分範囲の型（TASK-311）の所在・部分範囲の型と作る口（1/5）・確かめ方・入れ子の絞りと解放の後の型検査（2/5）・境界の入力の試験（3/5）・入れ子と全体の範囲の試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 801a89d）・範囲と全体を束縛の値へ写す口（6/6） |
| `docs/mapped-range.md` | 書き込み用のビューの型（TASK-312）の所在・書き込み用のビューの型と長さ・空の判定（1/4）・確かめ方・範囲の絞り（2/4）・境界の入力と絞りの試験（3/4）・完了の条件の確かめ（4/4） |
| `docs/memory-pool-ranges.md` | 割り当ての方針の値と範囲の表の所在（TASK-1799）・位置を指定して置く口と続いた空き（TASK-1817） |
| `docs/memory-usage-report.md` | device のメモリの使用量・予算・上限の報告（TASK-1827）の型・操作・数え方・試験・確かめ（8/8） |
| `docs/buffer-map-ports.md` | バッファの対応付けの操作（TASK-2959）の所在・操作の形・実装ごとの返し・Metal の背後実装の動き・CUDA の背後実装の動き・試験用の device の動き・`STRICT_WEBGPU_COMPLIANCE` を持たせた device・試験・確かめ方・完了の条件の確かめ（4/4） |
| `docs/buffer-staging-write.md` | 確定したときだけバッファへ書く値（`MemoryOps::write_buffer_with`）の所在・操作の形・実装ごとの返し・試験用の device の動き・包む型・試験・確かめ方（TASK-2965） |
| `docs/collective-group.md` | 名前を付けた group と rank の型・集合通信の完了の値と模擬の参加者の所在・完了の条件の確かめ（4/4）（TASK-1801） |
| `docs/collective-ops.md` | 集合通信の要求の型と検査・投入の突き合わせの所在・拒否・試験・完了の条件の確かめ（5/5）（TASK-1802） |
| `docs/unsafe-policy.md` | `unsafe` の局所化・不変条件の書式・個数テストの枠の形・個数が変わるときの扱い（TASK-9） |
| `docs/unsafe-policy-current-values.md` | `unsafe` の局所化の文書の、base ごとの今の値の補い（TASK-9） |
| `docs/inventory-trace-check.md` | 一覧と項目の対応を確かめる検査（TASK-16）の所在・検査のスクリプト・対応するテスト・確かめ方・追随分の取り込みの手順（TASK-17） |
| `docs/implementation-scope.md` | 実装に含める範囲の決定の記録の所在と、本リポの現状の事実（TASK-43） |
| `docs/vulkan-operand-extraction.md` | Vulkan の成果物からオペランドの宣言を取り出す道具の所在と、本リポの現状の事実・置き場と有効になる条件・公開面・取り出す内容と対象・対象外の形と拒否する入力・振る舞いとテストの対応・確かめ方（TASK-98）・binding ごとの不明を返す関数・入口の名前で絞る関数（TASK-513） |
| `docs/dx12-compute-check.md` | DX12 の compute に関する点検の記録の所在と、本リポの現状（feature・モジュール・公開面・数え方・Windows の clippy）の事実・本リポでの反映の方針（TASK-236） |
| `docs/dx12-compute-dep-check.md` | DX12 の compute の 2 組の依存グラフの検査の組・target・判定の名前・回帰テスト・確かめ方と、完了の条件の確かめ（6/6）（TASK-234） |
| `docs/ci-job-split.md` | CI の分け方の決定の記録の所在と、本リポの CI の現状（ジョブ・runner・呼ぶ make）の事実・今の値の補い（base d082bc1）・今の値の補い（base 55fd9c1）・今の値の補い（base 5fa953d）（TASK-18）・今の値の補い（base 3c5c6d1）・今の値の補い（base 7cb3d6e） |
| `docs/ci-device-free-jobs.md` | 機材の要らないジョブの枠の所在と、本リポの現状の事実・枠の対象・分類（どのジョブに足すか）・実行場所・失敗したときの扱い・`ci-frame-check`・規則とテストの対応・検査を足すときの手順・確かめ方（TASK-112） |
| `docs/ci-device-free-jobs-make-targets.md` | `ci.yml` が呼ぶ検査と make ターゲットの対応 |
| `docs/ci-device-free-jobs-notes.md` | 枠の頁と対応の頁の今の値の補いと、`verify-macos` に足した検査 |
| `docs/wasm32-node-foundation.md` | wasm32 のビルドと Node での照合の土台の所在と、本リポの現状の事実・別 workspace `wasm/` の所在と検査の入口・Node での照合の土台・arm64 のジョブ・完了の条件の確かめ（6/6）・本リポでの反映の方針（TASK-22） |
| `docs/wasm32-node-foundation-size.md` | wasm32 の glue 込みの量の測定（`scripts/wasm-size.sh`）と、その記録・完了の条件の確かめ・export の確かめ・測り直し（TASK-247） |
| `docs/wasm32-node-foundation-supplements.md` | wasm32 のビルドと Node での照合の土台の、記録した節の後の今の値の補い（TASK-22） |
| `docs/wasm32-web-load-check.md` | web の出力を Node で読み込む検査の所在と、本リポの現状の事実・読み込みの枠と判定（1/4）・ビルドの経路（2/4）・make ターゲットと CI（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 801a89d）（TASK-248）・計算の 10 項目の呼び出しと戻りの判定（5/7）・`wasm-macos` ジョブでの本体の実行（6/7）・完了の条件の確かめ（7/7）・段（5/7〜7/7） |
| `docs/wasm32-bundler-load-check.md` | bundler の出力を実際の bundler で読み込む検査の所在と、本リポの現状の事実・記録の所在・道具の導入（TASK-249）・`bundler` の出力の読み込みの検査（2/4）・`wasm-arm64` ジョブでの本体の実行（3/4）・完了の条件の確かめ（4/4）・段（1/4〜4/4） |
| `docs/wasm32-glue-exports.md` | wasm32 の glue の export の所在と、本リポの現状の事実・行列積と ISA のビット（1/4）・要素ごとの演算（2/4）・部分 Top-k（3/4）・完了の条件の確かめ（4/4）（TASK-2957） |
| `docs/wasm32-native-parity.md` | wasm32 とネイティブの出力の比べの所在と、本リポの現状の事実・入力とネイティブの参照を書き出す道具（1/5）・生成の入力の行と 2 つのビルド（2/5）・GEMM の 9 行（3/5）・出力の保存と数え直し（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 5ea11ff）（TASK-994）・Node での照合の部分 Top-k の種類（1/4）・部分 Top-k の入力とネイティブの参照（2/4）・部分 Top-k の 10 行（3/4）・完了の条件の確かめ（4/4）（TASK-996）・Node での照合の要素ごと演算の種類（1/4）・要素ごと演算の入力とネイティブの参照（2/4）・要素ごと演算の 8 行（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 42731d8）・要素ごと演算のネイティブの NEON の比べ（5/5）（TASK-997）・Node での照合の閾値の比べ（1/4）・閾値の比べと共通の道具の突き合わせ（2/4）・simd128 のビルドの `gemm_simd` の 3 行（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base e416527）・ネイティブの NEON の参照と `gemm_simd` の 3 行（5/5）（TASK-995）・Node での照合の特殊値の入力の種類（1/6）・GEMM の 14 ケースの入力と 2 つの参照（2/6）・要素ごと演算と部分 Top-k のケース（3/6）・特殊値の入力の比べと共通の道具の突き合わせ（4/6）・特殊値の入力の 68 行（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base 0f8b01c）・今の値の補い（base fbbd70d）・今の値の補い（base 2f35b9e）（TASK-999）・連鎖の比べ（TASK-1000） |
| `docs/wasm32-stub-flow.md` | stub device の代表フローの確かめの所在と、本リポの現状の事実・native の単体試験（1/3）・wasm32 の Node での照合（2/3）・完了の条件の確かめ（3/3）（TASK-642） |
| `docs/wasm32-operand-check.md` | 引数の宣言の検査の判定を wasm32 の glue から返す export の所在と、本リポの現状の事実・所在・符号化・判定の ID・export の振る舞い・試験・入力の表（2/4）・Node での比べ（3/4）・完了の条件の確かめ（4/4）・入力の表の残りの行（TASK-427） |
| `docs/wasm32-build.md` | wasm32 向けの cdylib（`crates/wasm-abi`）の所在と scalar 版・simd128 版のビルド・2 版の判別と型・cfg の確かめ・現状の事実・CI への組み込み（TASK-237 の 1/4〜4/4）・simd128 の cfg の検査の CI での実行・完了の条件の確かめ（2/2）・今の値の補い（base ed82c18）・今の値の補い（base 2f35b9e）（TASK-2954）・依存の crate の rustdoc JSON での型の照合（1/3）・CI の deny ジョブでの本体の実行（2/3）・完了の条件の確かめ（3/3）（TASK-237）・今の値の補い（base 80164f4） |
| `docs/cpu-ops.md` | 契約の crate の CPU の演算（`cpu_ops`）の所在と、型と scalar 版（1/5）・wasm32 の simd128 版（2/5）・CPU 参照と比べる試験（3/5）・版の選択の試験（4/5）・完了の条件の確かめ（5/5）・simd128 でないビルドの版（7/9）・simd128 の構成の試験の型検査と lint（8/9）・完了の条件の確かめ（9/9）・aarch64 の NEON 版（11/12）・完了の条件の確かめ（12/12）（TASK-1351）・部分 Top-k の 2 メソッドと番兵（1/3）・部分 Top-k を CPU 参照と比べる試験（2/3）・部分 Top-k の完了の条件の確かめ（3/3）・今の値の補い（base 25d8dc2）・今の値の補い（base 42731d8）・今の値の補い（base e416527）・今の値の補い（base 0f8b01c）・今の値の補い（base ed82c18）・今の値の補い（base 2f35b9e）・今の値の補い（base dd1a116）（TASK-1352） |
| `docs/cpu-ops-surface-check.md` | 契約の crate の `cpu_ops` の公開の型と feature の有無の確かめの所在・feature `cpu-ops` を外した構成のコンパイル失敗の試験（1/4）・`contract-core` だけの組（2/4）・公開の型と trait の形の試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 25d8dc2）・今の値の補い（base 0f8b01c）・今の値の補い（base ed82c18）・今の値の補い（base 2f35b9e）（TASK-2457） |
| `docs/cpu-ops-elementwise-check.md` | 要素ごとの演算の出力の全要素が書かれることの試験の所在・出力の全要素が書かれることの試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 25d8dc2）・今の値の補い（base 42731d8）・今の値の補い（base 0f8b01c）・今の値の補い（base 2f35b9e）（TASK-2455） |
| `docs/cpu-ops-elementwise-special.md` | 要素ごとの演算の NaN・±Inf・±0 の確かめの所在・NaN・±Inf・±0 の入力を当てる試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base fbbd70d）・今の値の補い（base 2f35b9e）（TASK-2456） |
| `docs/cpu-ops-gemm-scalar-rules.md` | 行列積の scalar 版の積和の順と特殊値の確かめの所在・積和の順と特殊値の入力の試験（1/2）・完了の条件の確かめ（2/2）（TASK-2445） |
| `docs/cpu-ops-gemm-wasm-rules.md` | wasm32 の行列積の和の順の確かめの所在・語ごとのビットで比べる参照の種類（1/3）・和の順の参照と 9 行（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 8a43647a）（TASK-2447） |
| `docs/cpu-ops-gemm-neon-rules.md` | 行列積の aarch64 の neon 版の和の順と k の端数の確かめの所在・和の順と k の端数の試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 8a43647a）（TASK-2446） |
| `docs/cpu-ops-gemm-special.md` | 行列積の simd 版に NaN・±Inf・±0 の入力を当てる確かめの所在・NaN・±Inf・±0 の入力を当てる試験（1/2）・完了の条件の確かめ（2/2）（TASK-2448） |
| `docs/cpu-ops-gemm-zero-dims.md` | 行列積の m・k・n に 0 を含む入力の確かめの所在・0 を含む入力の試験（1/4）・Node での照合の種類（2/4）・0 次元のケースと行（3/4）・完了の条件の確かめ（4/4）（TASK-2449） |
| `docs/cpu-ops-length-mismatch.md` | 行列積と要素ごとの演算の長さの合わない入力の確かめの所在・長さの合わない入力の試験（4/6）・Node での行（5/6）・完了の条件の確かめ（6/6）（TASK-2460） |
| `docs/cpu-ops-chain-observation.md` | GEMM から部分 Top-k へ渡す連鎖の観測の試験の所在・連鎖の入力と 2 通りのスコアの 3 指標の試験（1/4）・境界の差を小さくした入力の試験（2/4）・完了の条件の確かめ（4/4）（TASK-998）・結果がスコア列だけで決まることの試験（TASK-2454）・完了の条件の確かめ（TASK-2454） |
| `docs/wasm32-backend-check.md` | 背後実装の feature を付けた wasm32 の検査（TASK-238 の 1/2）の所在・行の表・回帰テストとの対応・本リポの現状での実行結果・確かめ方・依存グラフの記録と完了の条件の確かめ（2/2）・今の値の補い（base 3e32680） |
| `docs/wasm32-compile-probe-check.md` | wasm32 のコンパイル試験の検査（TASK-239）の所在と、本リポの現状の事実・wasm32 のコンパイル試験の検査と回帰テスト（1/4）・wasm-verify からの呼び出し（2/4）・CI への組み込み（3/4）・完了の条件の確かめ（4/4）・試験の行と回帰テスト（1/2）・完了の条件の確かめ（2/2）（TASK-553）・検査の関数とハッシュの関数の行（TASK-479）・完了の条件の確かめ（TASK-479） |
| `docs/test-frame.md` | 共通の試験の枠の所在と、本リポの現状の事実・置き場と有効になる条件・公開面・振る舞い・振る舞いとテストの対応・入れていないもの・確かめ方（TASK-23） |
| `docs/test-frame-device-check.md` | 試験の枠が取った device を照らす口（TASK-2945）の所在と、本リポの現状の事実・照らす順と返す値（1/3）・Metal の宣言の試験（2/3）・食い違いと取れない device の試験（2/3 の続き）・完了の条件の確かめ（3/3）・段の表 |
| `docs/rerun-frame.md` | 流し直しの枠と前の記録と比べる道具の所在・振る舞い・対応するテスト・確かめ方・完了の条件の確かめ（8/8）・今の値の補い（base 5ea11ff）・今の値の補い（base 42731d8）・今の値の補い（base e416527）・今の値の補い（base 0f8b01c）・今の値の補い（base 3e32680）（TASK-29） |
| `docs/route-evidence.md` | 経路の突き合わせの道具の所在と、本リポの現状の事実・値の型と 1 回の呼び出しの照合（1/4）・呼び出しの数え上げと試験の枠への受け渡し（2/4）・下-2 の経路の報告と模擬の呼び出しの突き合わせ（3/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い（base 2373576）・Metal の device で読み戻した値の突き合わせ（TASK-922） |
| `docs/ptx-instruction-search.md` | PTX の命令の検索の道具の所在と、本リポの現状の事実・検索の関数（1/4）・手で書いた入力の試験（2/4）・結果を 1 行ずつ出す例（3/4）・完了の条件の確かめ（4/4）（TASK-100） |
| `docs/metal-air-search.md` | Metal の中間表現の命令の検索の道具の所在・検索の規則・8 つの数の判定・確かめ方の手順・N・G のソースのオフラインのコンパイルと検索の試験（2/4）・実行時に書き出した binary archive の検索と判定の試験（3/4）・完了の条件の確かめ（4/4）（TASK-937） |
| `docs/spirv-repro-check.md` | SPIR-V の出力の再現を確かめるスクリプトの所在と、使い方・標準出力の行の形・終了コードと標準エラー・一時ディレクトリの扱い・偽のコマンドで差し替える口と回帰テスト・本物のコマンドで流す例（TASK-99） |
| `docs/public-name-check.md` | 公開 API の名前の検査の決定の記録の所在と、本リポの現状（スクリプト・設定・公開面）の事実・決定表の語彙の検査（TASK-142）・本リポでの反映の方針（TASK-14・TASK-113） |
| `docs/doctest-error-code-check.md` | doctest の `compile_fail,E…` のエラーコードの照合の所在・振る舞い・回帰テスト・確かめ方・今の値の補い（base 801a89d） |
| `docs/core-deps-check.md` | 共通の crate の外部依存の一覧の完全一致と feature の転送の検査の所在・照合の規則・対応するテスト・TASK-13 の検査との突き合わせ・確かめ方（TASK-258） |
| `docs/exec-deps-check.md` | 下-2 の依存の向きの検査の所在・検査の本体（1/4）・回帰テストと向きの違う依存の陽性対照（2/4）・CI への組み込み（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 6b35dd9）・今の値の補い（base 48025c6）・今の値の補い（base f4b9d8f）・今の値の補い（base 2373576）・今の値の補い（base 904126a）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）（TASK-259） |
| `docs/exec-surface-check.md` | 下-2 の走査の所在・下-2 のソースの環境変数・ファイルの読み取りの走査（1/6）・既定の feature の公開の面にある試験用の口の名前の走査（2/6）・操作を実行する関数の戻り値の型と一覧に無い公開の関数の走査（3/6）・一時 workspace を走査する口と実物の下-2 を写した変異体（4/6）・CI への組み込み（5/6）・完了の条件の確かめ（6/6）・段の表・今の値の補い（base f4b9d8f）・今の値の補い（base 2373576）・今の値の補い（base 904126a）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）（TASK-923） |
| `docs/public-api-sdk-check.md` | 公開 API と共通の crate の依存にチップの SDK の crate が無いことの検査の所在・振る舞い・対応するテスト・確かめ方（TASK-13） |
| `docs/public-api-wgpu-check.md` | 公開 API に wgpu の型が無いことの検査の所在・振る舞い・対応するテスト・確かめ方（TASK-10） |
| `docs/public-api-contract-check.md` | 契約の crate の実物に当てた公開 API の検査の確かめの所在と、本リポの現状の事実・本番の feature の組と --all-features での wgpu 系の参照（1/4）・外部 crate の一覧とチップの SDK の型（2/4）・公開 API の検査の実行の記録（3/4）・外部 crate の一覧（4/4）・完了の条件の確かめ（4/4）・段の表・本リポでの反映の方針（TASK-253） |
| `docs/compute-public-api-check.md` | compute の公開の型に当てた公開 API の検査の所在・対象の型と所在・検査ごとの走査の範囲・観測の記録・確かめ方（TASK-770） |
| `docs/public-api-webgpu-check.md` | 公開 API の検査（TASK-241）の所在と、本リポの現状の事実・現状と前提の確認（1/6）・(1) の検査の実装（2/6）・(1) の検査の試験（3/6）・(2) の検査の実装と試験（4/6）・(3) の検査の実装と試験（5/6）・CI への組み込みと完了の条件の確かめ（6/6）・名前に WebGPU の語を含む公開の操作・型（TASK-155）・現状と前提の確認（1/4）・SubmitToken を受ける公開の口の検査の実装（2/4）・SubmitToken を受ける口の検査の試験（3/4）・未投入の印の試験（4/4）・完了の条件の確かめ（4/4）（TASK-313）・macOS の組でも流す（TASK-155 の 4/5） |
| `docs/dep-graph-wgpu-check.md` | 依存グラフの wgpu 系 crate の検査の所在・出力の読み方・数え方の定義の所在と変える手順・確かめ方（TASK-11） |
| `docs/contract-feature-check.md` | `default` feature とテスト・診断専用 feature の検査（TASK-226）の所在と、本リポの現状の事実・現状と前提の確認（1/3）・実装（2/3）・CI への組み込み（3/3）・今の値の補い（base 25d8dc2）・今の値の補い（base eda0509）・今の値の補い（base 3cd4a0c）・今の値の補い（base 2847d3c） |
| `docs/profile-switch-check.md` | プロファイルの切替の検査（TASK-227）の所在と、本リポの現状の事実・プロファイルの feature と crate の構成の試験（1/4）・プロファイルごとの試験の本数の検査（2/4）・CI への組み込み（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 25d8dc2）・今の値の補い（base 0f8b01c） |
| `docs/ext-interop-build-check.md` | `ext-interop` と片方の背後実装の組のビルドの確かめ（TASK-231）の所在と、本リポの現状の事実・現状と前提の確認（1/4）・実装（2/4）・テスト（3/4）・完了の条件の確かめと 3 構成の結果の記録（4/4）・依存の承認の件数の現状・今の値の補い（base 25d8dc2）・今の値の補い（base 3e32680） |
| `docs/all-features-link-check.md` | 全 feature の型検査と動的ロードの宣言の確かめ（TASK-230）の所在と、手順と宣言の固定（1/2）・完了の条件の確かめ（2/2） |
| `docs/feature-gate-compile-check.md` | feature ゲートのコンパイル失敗の試験（TASK-233）の所在と、本リポの現状の事実・段・CI への組み込み（3/4）・完了の条件の確かめ（4/4）・本リポでの反映の方針・依存の承認の件数の現状・アイテムへの差し替え（5/7・6/7）・完了の条件の確かめ（7/7）・今の値の補い（base 25d8dc2）・今の値の補い（base 3e32680）・今の値の補い（base 2847d3c） |
| `docs/profile-dep-graph-check.md` | 依存グラフのプロファイルごとの検査の所在・出力の読み方・数え方の定義の所在・陽性対照・確かめ方・完了の条件の確かめ（5/6）・プロファイルごとの件数の記録（6/6）（TASK-228）・現状と前提の確認（1/6）（TASK-229）・Graphics（Vulkan）の組の検査（2/6）・Graphics と相互運用の組の検査（3/6）・選んでいない SDK と比較基準の差の検査（4/6）・試験（5/6）・完了の条件の確かめと件数・差の記録（6/6）・今の値の補い（base 3e32680）（TASK-229） |
| `docs/upper-layer-check.md` | 上の層の検査の所在・出力の読み方・振る舞いと対応するテスト・確かめ方（TASK-15） |
| `docs/upper-compute-path.md` | 上の層の device・queue・記録先・投入の印の型の所在・型ごとの動き・feature・確かめ方（TASK-2386）・device・queue・記録先・投入の印の型（1/5）・compute のパスの開始と終了（2/5）・バッファの包み（3/5）・試験用の device での試験（4/5）・完了の条件の確かめ（5/5）・パイプライン・束縛の組・dispatch（6/7）・完了の条件の確かめ（7/7）・今の値の補い（base 2f36d3d）・今の値の補い（base c956c96）・今の値の補い（base c395d46） |
| `docs/upper-source-check.md` | 上の層のソースの走査の所在と、本リポの現状の事実・環境変数・ファイルの読み取りとグローバルな状態の走査（1/4）・関数ごとの契約の呼び出しと失敗の構築の走査（2/4）・CI への組み込み（3/4）・完了の条件の確かめ（4/4）・`dispatch_workgroups` の行・同じ名前の定義が複数ある関数の行（5/5）・段の表・今の値の補い（base f4b9d8f）・backend の隠しの口の走査（TASK-2387） |
| `docs/upper-layer-crate-check.md` | 上の層の crate の実物に当てた検査の記録の所在と、本リポの現状・unsafe と直接依存の記録（1/3）・単独のビルドと feature の木の記録（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 6a62700）・今の値の補い（base 2f36d3d）・今の値の補い（base c956c96）・今の値の補い（base f4b9d8f）・今の値の補い（base 55fd9c1）・今の値の補い（TASK-2386 の 7/7）（TASK-262） |
| `docs/cross-layer-types.md` | 層をまたぐ型の受け渡しの試験の所在・層をまたぐ受け渡しの試験（1/2）・完了の条件の確かめ（2/2）・段の表・今の値の補い（base 2f36d3d）・今の値の補い（base c956c96）・下-2 の計算の補い（TASK-260） |
| `docs/upper-exec-same-device.md` | 上の層と下-2 を 1 つの device で通す試験の所在・上の層と下-2 を 1 つの device で通す試験（1/3）・上の層の検査を新しい試験を含む構成に当てた記録（2/3）・完了の条件の確かめ（3/3）・段の表・今の値の補い（base c956c96）・今の値の補い（base f4b9d8f）・今の値の補い（base 904126a）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 55fd9c1）・今の値の補い（TASK-2386 の 7/7）（TASK-261）・CPU の経路の試験の補い（TASK-260） |
| `docs/upper-dispatch-check.md` | 上の層と下-1 の直接を比べる試験の所在・比べ方・device に触らない試験・device の要る試験・確かめ方・完了の条件の確かめ（4/4）（TASK-2403）・CUDA の `CudaC` のカーネルの組み立て（1/5）・CUDA の device の要る試験（2/5）・完了の条件の確かめ（5/5）（TASK-2425）・段の表 |
| `docs/upper-failure-check.md` | 失敗の値が上の層を通しても同じかを見る手順の所在・手順と照らす値・試験用の device の試験・確かめ方（TASK-2426） |
| `docs/baseline-positive-control.md` | 比較基準への陽性対照の所在・出力の読み方・振る舞いと対応するテスト・確かめ方（TASK-12） |
| `docs/public-api-diff.md` | 公開 API の差分の道具の所在・2 つの JSON の作り方・流し方・振る舞いと対応するテスト・確かめ方・完了の条件の確かめ（5/5）（TASK-17）・シグネチャまで比べる（TASK-1519） |
| `docs/publish-check.md` | crate を公開する前に流す照合（`scripts/publish-check.sh`）の所在・出す中身と公開する側の文書を照らす（`text`）・tag と `.crate` を照らす（`tag`）・公開 API の抽出を残し、版の間で比べる（`api-record`・`api-diff`）・公開の前に流す順・振る舞いとテストの対応・確かめ方（TASK-1519） |
| `docs/measurement-record.md` | 測定の記録の形式と置き場の決定の記録の所在と、本リポの現状（コード・検査・既存の書式の文書）の事実・本リポでの反映の方針（TASK-28）・本体の種類と検出の結果の記録（TASK-1088） |
| `docs/measurement-tool.md` | 性能を測る共通の道具の所在・本リポの現状の事実・形の設計（決定の記録のポインタと守る規約）・現状の形（3/8〜7/8・9/11・10/11）・完了の条件の確かめ（8/8）（TASK-27）・本リポでの反映の方針 |
| `docs/measurement-tool-current-values.md` | 性能を測る共通の道具の今の値と、足した部品（TASK-27。`docs/measurement-tool.md` から分けた頁）: 回の run_ids との突き合わせ（TASK-2947）・CPU の演算の時間を測る bin（TASK-2960）・依存の承認の件数の現状・今の値の補い（base 3e32680・d082bc1・55fd9c1・2847d3c・592f8f19・c7a1954c）・probe の JSON から環境の断面を作る部品（TASK-2950） |
| `docs/perf-gate-rule.md` | 性能の値を採る前の門の規則の所在と、本リポの現状の事実・段の表・門の規則（2/4）・試験（3/4）・完了の条件の確かめ（4/4）・本リポでの反映の方針（TASK-1026） |
| `docs/perf-variation-rule.md` | 性能の判定の変動の幅の規則の所在と、本リポの現状の事実・形の設計（決定の記録のポインタと守る規約）・変動の幅の規則（3/6）・測り直しと判定不能の扱い（4/6）・再現の試験（5/6）・段の表・完了の条件の確かめ（6/6）・本リポでの反映の方針（TASK-1027） |
| `docs/detection-counting.md` | 変異体の検出の結果を数える道具の所在と、本リポの現状の事実・段の表・変異体ごとの分類（1/4）・下限・上限とセルのラベル（2/4）・コマンドと境界の入力の試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 55fd9c1）（TASK-1082） |
| `docs/detection-aggregation.md` | 無害な変異体の検出の結果を数える道具の所在と、本リポの現状の事実・段の表・無害な変異体ごとの分類（1/6）・偽陽性率の下限・上限とラベル（2/6）・経路ごとの合算と全経路で未達の読み（3/6）・成功基準の集約と報告の書式（4/6）・集約を出すコマンドと境界の入力の試験（5/6）・完了の条件の確かめ（6/6）（TASK-1083） |
| `docs/detection-manifest.md` | 変異体の一覧（TASK-1085）の所在と、本リポの現状の事実・一覧の型と JSON の書き出し・読み込み（1/6）・凍結の記録と一覧の SHA-256（2/6）・凍結の後の改変の検出（3/6）・件数と内訳・審査の記録・対象外の記録の検査（4/6）・検査のコマンドと合成の記入例と境界の入力の試験（5/6）・完了の条件の確かめ（6/6） |
| `docs/detection-review.md` | 審査の確認の記録（TASK-1086）の所在と、本リポの現状の事実・審査の確認の記録の型と JSON の書き出し・読み込み（1/4）・4 種類・割り当ての内側・打ち切りの秒数・推測の記録の検査（2/4）・検査のコマンドと合成の記入例と見本の変異体の試験（3/4）・完了の条件の確かめ（4/4） |
| `docs/detection-order.md` | 順序の記録（TASK-1087）の所在と、本リポの現状の事実・順序の記録の型と JSON の書き出し・読み込み（1/6）・順序の検査（2/6）・作業の場の記録・規則の型と見てはいけない物の混入の検査（3/6）・検査のコマンドと合成の記入例（4/6）・順序の逆転・混入・作り直しの見本と境界の入力の試験（5/6）・完了の条件の確かめ（6/6） |
| `docs/detection-means-table.md` | 検出手段の一覧表（TASK-1084）の所在と、本リポの現状の事実・一覧表の型と 1 行の JSON（1/4）・測定ごとの台帳と適用範囲の読み出し（2/4）・期待との照らしとコマンドと境界の入力の試験（3/4）・完了の条件の確かめ（4/4） |
| `docs/detection-d1.md` | 変異体の作業ツリーで cargo test を流す実行器（TASK-1090）の所在と、本リポの現状の事実・段の表・プロセスの監督（1/5）・試験の出力の読み取りと陽性の判定（2/5）・ビルドと試験の実行器と型で拒否の扱い（3/5）・判定を 1 行で出すコマンドと見本の変異体の試験（4/5）・完了の条件の確かめ（5/5） |
| `docs/clock-resolution.md` | 時刻の分解能の測定（TASK-2950）の所在と、本リポの現状の事実・CPU の時計の分解能（1/4）・GPU の時計の分解能と記録・完了の条件の確かめ（4/4） |
| `docs/metal-run-procedure.md` | Metal の実機での試験の実行手順（TASK-19）。手順を助けるスクリプト `scripts/metal-session.sh` の振る舞いと、回帰テストとの対応 |
| `docs/metal-device-request.md` | Metal の背後実装の device の取得・診断・確保（TASK-158）の所在・振る舞い・確かめ方 |
| `docs/metal-device-request-tests.md` | 同上の対応するテスト |
| `docs/metal-device-request-supplements.md` | 同上の今の値の補い・dispatch の拒否の試験・完了の条件の確かめ |
| `docs/metal-device-ownership.md` | Metal の背後実装の device の所有形態の所在と、`Imported` の取り込みと拒否（1/6）、`Shared` の共有（2/6）、`Imported` の device の要る試験（3/6）・`Shared` の device の要る試験（4/6）・背後実装の外から中身を読まないことの検査の試験（5/6）・完了の条件の確かめ（6/6）（TASK-170） |
| `docs/metal-device-identifiers.md` | Metal の device の `registry_entry_id` と `fingerprint` の所在・振る舞い・試験（TASK-1417） |
| `docs/metal-request-no-fallback.md` | Metal の背後実装の request の組み合わせの検査と失敗の伝播の試験（TASK-277）の所在と、本リポの現状の事実・組み合わせの検査と失敗の伝播の試験（1/2）・完了の条件の確かめ（2/2）・provider の request の呼び出しの数（3/5）・ほかの背後実装の provider の呼び出しが 0 回であることの試験（4/5）・完了の条件の確かめ（5/5） |
| `docs/metal-profile-returns.md` | Metal の背後実装の `CpuOnly` の要求と鍵の一覧の外の機能 ID の返し（TASK-167）の所在と、本リポの現状の事実・`CpuOnly` の拒否と一覧の外の機能 ID（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/metal-compile-options.md` | Metal の `create_pipeline` のコンパイルのオプション（TASK-774）の所在と、本リポの現状の事実・オプション付きの入力の生成（1/3）・device の要る生成の試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base da4f3d1）・投入と CPU の参照との比べ・既定の `Msl` の比べ（TASK-487）・完了の条件の確かめ（TASK-487 の 2/2） |
| `docs/metal-error-mapping.md` | Metal の背後実装の作成・提供しない操作のエラーの写し方（TASK-278）の所在と、本リポの現状の事実・device の要る試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/metal-unsupported-input.md` | Metal の対応しない入力の拒否の確かめ（TASK-244）の所在と、本リポの現状の事実・中身の整った入力の拒否（1/2）・確かめ方・完了の条件の確かめ（2/2）・`create_pipeline_checked` の拒否（TASK-488）・完了の条件の確かめ（TASK-488 の 2/2） |
| `docs/metal-ext-accessors.md` | Metal の背後実装の拡張アクセサ（TASK-195）の所在と、本リポの現状の事実・4 つのアクセサの返り・device の要る試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/metal-artifact-failure-check.md` | Metal の背後実装の MSL のコンパイルの失敗と無い入口名の返し（TASK-489）の所在と、本リポの現状の事実・compute の入口ごとの返しの試験と結果の名前の部品（1/3）・パイプライン状態の作成が失敗しうる入力の候補の試験と出力の行の形（2/3）・完了の条件の確かめ（3/3） |
| `docs/metal-create-pipeline-checked.md` | Metal の背後実装の宣言とカーネル引数を突き合わせてからのパイプラインの生成（TASK-435）の所在と、本リポの現状の事実・コンパイルの数えと dtype の対応の全組の試験（TASK-570 の 1/4）・`MslWithOptions` の入力での C2 の試験（TASK-570 の 2/4）・完了の条件の確かめ（TASK-570 の 3/4） |
| `docs/metal-wgsl-input.md` | Metal の背後実装の WGSL の入力（TASK-496）の所在と、本リポの現状の事実・段の順・失敗の値・投入の照らし・試験の一覧・完了の条件の確かめ（5/5） |
| `docs/metal-wgsl-extensions.md` | Metal の device の `enable`・`requires` の受理と拒否を問合せと照らす試験（TASK-1639）の所在と流し方 |
| `docs/metal-pipeline-reflection.md` | Metal のパイプラインの reflection の取り出し（TASK-493）の所在と、本リポの現状の事実・値の型と対応表（1/4）・reflection の取り出し（2/4）・device の要る試験（2/4・3/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い（base 3cd4a0c） |
| `docs/metal-artifact-hooks.md` | Metal の成果物の検査の口（`artifact-inspection` の裏の `ArtifactHooks`、TASK-492）の所在と、本リポの現状の事実・共通の crate の口（1/8）・パスとファイルの部品（2/8）・Metal の上書き（3/8）・device の要る試験（3/8〜7/8）・完了の条件の確かめ（8/8）・段の表・宣言つきで archive から作る口（TASK-497 の 1/6） |
| `docs/metal-dispatch-record.md` | Metal の dispatch の記録（TASK-775）の所在と、本リポの現状の事実・記録の前の検査（1/5）・最後に使った投入と解放の保留（2/5）・記録と積み（3/5）・device の要る試験（4/5）・完了の条件の確かめ（5/5）・段の表・今の値の補い（base f433877）・今の値の補い（base 2847d3c）・今の値の補い（base 075fb6da）・今の値の補い（base 36d319c8）・今の値の補い（base 420345fa）・今の値の補い（base e75dc932）・パイプラインの出どころの印（TASK-2968 の 1/10）・WGSL から作ったパイプラインの照らし（TASK-496 の 3/5） |
| `docs/metal-dispatch-record-path.md` | Metal の dispatch の記録と投入の経路（TASK-67）・バッファの表の錠を取る回数（1/5）・引数の照らしの使い捨ての列（2/5）・投入で記録を写さない（3/5）・番号で引く表のハッシュ（4/5）・完了の条件の確かめ（5/5） |
| `docs/metal-dispatch-checked.md` | Metal の投入の前の検査の上書き（TASK-436）の所在と、本リポの現状の事実・上書きの振る舞い（1/5）・宣言の照らしの関数の試験（2/5）・device の要る試験（3/5・4/5）・完了の条件の確かめ（5/5）・段の表・今の値の補い（base 2847d3c） |
| `docs/metal-checked-bindings.md` | Metal の照らしを 1 回にまとめる `check_bindings`・`dispatch_prechecked` の上書きの動き・試験・確かめ方（TASK-437） |
| `docs/metal-constant-total.md` | Metal の定数の上限と合計の検査（TASK-431）の所在と、本リポの現状の事実・振る舞い・試験 |
| `docs/metal-function-constant-check.md` | Metal の必須の function constant の検査（TASK-490）の所在と、本リポの現状の事実・振る舞い・試験・実行時に受けた GEMM の入口の定数なしの入力の試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/metal-dispatch-check.md` | Metal の背後実装の dispatch の記録時の照らし（TASK-776）の所在と、本リポの現状の事実・dispatch_dims の 0 と上限の照らし（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/metal-dispatch-usage.md` | Metal の dispatch の束縛の用途の検査（TASK-1806）の所在と、本リポの現状の事実・束縛の用途の照らし（1/3）・用途の申告と申告のない操作の拒否の device の要る試験（2/3）・完了の条件の確かめ（3/3）・段 |
| `docs/metal-multi-dispatch-submit.md` | Metal で同じカーネルを N 回記録して 1 回で投入する試験（TASK-637）の所在と、本リポの現状の事実・流しの本体と CPU の参照（1/4）・N=1 と N=8 の device の要る試験（2/4）・N を増やす device の要る試験（3/4）・完了の条件の確かめ（4/4） |
| `docs/metal-dispatch-bindings.md` | Metal の `dispatch_ex` の束縛と定数の渡し方の試験（TASK-433）の所在と、本リポの現状の事実・束縛・定数の渡し方の試験・2 つのフローの共通の本体・2 つのフローの共通の入力・参照・判定・device の要る試験・段の表 |
| `docs/metal-compute-rejections.md` | Metal の背後実装のロスト・能力不足・取り違えの後の compute の操作の試験の対応（TASK-784）の所在と、本リポの現状の事実・試験と入力の対応・確かめ方・完了の条件の確かめ（2/2） |
| `docs/metal-dispatch-handle-check.md` | Metal の背後実装の dispatch に渡すハンドルの拒否の試験（TASK-434）の所在と本リポの現状・device の要る試験（1/3・2/3）・確かめ方・完了の条件の確かめ（3/3）・段 |
| `docs/metal-dispatch-limit-check.md` | Metal の `dispatch_checked` の上限ちょうどの束縛と上限超過の拒否の試験（TASK-495）の所在と本リポの現状・device の要る試験（1/2）・確かめ方・完了の条件の確かめ（2/2）・段 |
| `docs/metal-gemm-arm.md` | 測定の別 workspace の Metal 直接の GEMM の腕の crate（TASK-1008）の所在と、本リポの現状の事実・カーネルのソースの取得と照合（2/5）・Metal 直接の GEMM の腕（3/5）・門の run の device の試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base ae152fb）・今の値の補い（base 2847d3c）・今の値の補い（base e5572007） |
| `docs/metal-coopmat-gemm-arm.md` | 測定の別 workspace の Metal 直接の cooperative matrix の GEMM の腕（TASK-1009）の所在と、本リポの現状の事実・MSL と起動の形（1/4）・metallib の作成と腕の手順（2/4）・門の run の device の試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 2847d3c） |
| `docs/metal-source-gemm-arm.md` | 実行時に照らすソースの Metal 直接の GEMM の腕（TASK-1009）の所在と、本リポの現状の事実・取得の道具の 5 引数の形（5/7）・実行時に照らすソースの腕の手順（6/7）・門の run の device の試験（7/7）・完了の条件の確かめ（7/7）・今の値の補い（base 2847d3c） |
| `docs/metal-kernel-accept.md` | 実行時に受けるカーネルの受け付けの道具（measure の crate）と、契約の crate の単体試験の GEMM・GEMM→加算→Relu・バッチの積和と部分 Top-k の device の要る試験（TASK-485）の所在と、本リポの現状・一覧のファイルの形（1/6）・一覧の 1 行の受け付け（2/6）・起動の形と CPU の参照（3/6）・契約の crate の単体試験の所在（4/6）・device の要る試験（4/6）・3/6 の口の移しの補い・バッチの積和と部分 Top-k（5/6）・完了の条件の確かめ（6/6）・今の値の補い（TASK-433 の試験） |
| `docs/metal-msl-options-run.md` | 数学モードと関数の精度を付けた MSL の受け付けと投入（TASK-486）の所在と、本リポの現状・数学モードと関数の精度を付けた入力で一覧の全入口を受け付けるコマンド（1/5）・4 つのカーネルの照らし（2/5）・数学モード Safe の MSL と metallib の 17 ケース（3/5）・定数と精度を付けた作成と投入（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base c205da94） |
| `docs/metal-checked-parity-run.md` | Metal の `create_pipeline_checked` の経路の 17 ケースと -0.0 の追加入力（TASK-978）の所在と、本リポの現状・純粋な部品（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/metal-options-coopmat-run.md` | Metal の協調行列の GEMM の MSL を `MslWithOptions`（`Safe`）の公開の口で流す試験（TASK-984）の所在と、本リポの現状・純粋な部品（1/4）・device の要る試験（2/4）・完了の条件の確かめ（4/4） |
| `docs/metal-metallib-parity-run.md` | Metal の metallib の経路の 17 ケース（TASK-979）の所在と、本リポの現状・試験・完了の条件の確かめ |
| `docs/metal-metallib-input.md` | Metal の metallib のバイト列から compute パイプラインを作る入力（TASK-1680）の所在・口ごとの扱い・動き・一時ファイル・試験 |
| `docs/metal-archive-repro.md` | Metal の binary archive の書き出しの再現の試験（TASK-497）の所在・部品と直列の試験（2/6）・4 プロセス同時 5 ラウンドの並行の試験（3/6）・差の位置の行とスレッド並列の試験（4/6）・既定の数学モードの観察（5/6）・出力の一致で判定する形（7/7） |
| `docs/metal-pvrtc-create-check.md` | Metal の device で PVRTC の形式のテクスチャの作成を試みる試験の所在と、本リポの現状の事実・試験の振る舞い・確かめ（2/2）（TASK-1380） |
| `docs/metal-offscreen-target.md` | Metal の背後実装の描画先の作成（TASK-377）の所在と、本リポの現状の事実・描画先の作成と描画の口（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 1f797625）・今の値の補い（base 78b65718） |
| `docs/metal-offscreen-target-formats.md` | Metal の背後実装の `Bgra8Unorm`・`Rgba32Float` の描画先の作成の試験（TASK-380）の所在と、本リポの現状の事実・`Bgra8Unorm`・`Rgba32Float` の描画先の作成の試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/metal-offscreen-sizes.md` | Metal の背後実装の `Rgba8Unorm` の描画先の大きさの作成の試験（TASK-381）の所在と、本リポの現状の事実・試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/metal-offscreen-checks.md` | Metal の背後実装の描画先の作成の入力の検査と失敗の値（TASK-382）の所在と、本リポの現状の事実・入力の検査と失敗の値（1/6〜3/6）・device の要る試験（4/6）・4 GiB の 1 枚の試験（5/6） |
| `docs/metal-offscreen-lost.md` | Metal の背後実装の模擬のロストの後の描画先の作成の試験（TASK-383）の所在と、本リポの現状の事実・模擬のロストの後の描画先の作成の device の要る試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/metal-render-pipeline.md` | Metal の背後実装の描画のパイプラインの作成（TASK-842）の所在と、本リポの現状の事実・描画のパイプラインの作成（1/6〜3/6）・device の要る試験（4/6・5/6）・段の表・完了の条件の確かめ（6/6） |
| `docs/metal-render-input-check.md` | Metal の描画パイプラインの生成の失敗の返りの確かめの所在と、本リポの現状の事実・中身の整った入力の拒否（1/2）・描画パイプラインの状態の生成の失敗の返り（1/2）・確かめ方・完了の条件の確かめ（2/2）（TASK-850） |
| `docs/metal-render-encoder.md` | Metal の背後実装の描画の記録先（TASK-843）の所在と、本リポの現状の事実・描画先の表の項目と照らす部品・`create_render_encoder` の記録先の作成・`create_render_encoder_with_depth` の記録先の作成・device の要る試験（4/4） |
| `docs/metal-render-draw.md` | Metal の背後実装の描画の記録（TASK-844）の所在と、本リポの現状の事実・照らす順と値の検査の部品（1/6）・`draw_ex` の記録（2/6）・`draw` の記録（3/6）・device の要る試験（4/6）・公開の口だけから呼ぶ契約テスト（5/6）・完了の条件の確かめ（6/6） |
| `docs/metal-render-draw-slots.md` | Metal の背後実装の描画の slots の照らし（TASK-432）の部品（1/4）・描画の記録への接続（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4） |
| `docs/metal-render-submit.md` | Metal の背後実装の描画の投入（TASK-845）の所在と、本リポの現状の事実・照らす順と拒む値・試験の一覧と件数・確かめ（4/4） |
| `docs/metal-target-copy.md` | Metal の背後実装の描画先からバッファへの写し（TASK-597）の所在と、本リポの現状の事実・照らす順・投入の時の動き・確かめ方 |
| `docs/metal-foreign-target.md` | Metal の別の device の描画先の拒否（TASK-384）の所在と、本リポの現状の事実・記録先の作成の拒否（1/3） |
| `docs/metal-render-timestamp.md` | Metal の背後実装の描画パスのタイムスタンプの書き込み（TASK-865）の所在と、本リポの現状の事実・照らす順・確かめ方 |
| `docs/metal-render-fixed-state.md` | Metal の背後実装の描画パスの固定機能の状態（TASK-858）の所在と、本リポの現状の事実・ビューポートとシザー矩形の値の検査（1/4）・4 つの設定の操作の照らす順と Metal への設定（2/4）・device の要る試験（3/4） |
| `docs/metal-capability-query.md` | Metal の背後実装の能力の問合せ（TASK-173）の所在と、本リポの現状の事実・能力の表と問合せ（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base c5c2151）・今の値の補い（base ebafd36d）・今の値の補い（base ac9dec9b）・今の値の補い（base f43f41b6）・今の値の補い（base c11c5493）・今の値の補い（base 03ae1ba9）・今の値の補い（base e0c2a0a8）・今の値の補い（base ec8c26b2）・今の値の補い（TASK-1824） |
| `docs/metal-family-answer.md` | Metal の背後実装の GPU family の問いの答えと能力の表の値（TASK-185）の所在と、本リポの現状の事実・問いの答えと能力の表の値（1/3）・答えを差し替えた device の試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base ebafd36d）・今の値の補い（base ec8c26b2） |
| `docs/metal-capability-probe.md` | Metal の背後実装の能力の問合せの probe（TASK-182）の所在と、本リポの現状の事実・登録の表と S3 を返す規則（1/4）・request の中の probe と接続（2/4）・device の試験（3/4）・完了の条件の確かめ（4/4） |
| `docs/metal-capability-ledger.md` | Metal の背後実装の能力の問合せの実装台帳（TASK-147）の所在と、本リポの現状の事実・台帳の表と S4 を返す規則（1/3）・query・query_ex への接続と device の試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/metal-compute-extension-capability.md` | Metal の背後実装の compute の拡張の鍵の問合せの値（TASK-2051）の所在と、本リポの現状の事実・鍵ごとの結果・対応するテスト・確かめ方・完了の条件の確かめ |
| `docs/metal-sync-combination.md` | Metal の背後実装の同期の組の問合せ（TASK-2047）の所在と、本リポの現状の事実・32 組の値・試験・流し方 |
| `docs/metal-vulkan-only-feature-query.md` | Metal の背後実装の Vulkan 専用の 4 機能の問合せの値（TASK-1226）の所在と、本リポの現状の事実・Vulkan 専用の 4 機能の行（2/4）・device の要る試験（3/4）・今の値の補い（base ac9dec9b）・完了の条件の確かめ（4/4）・今の値の補い（base f43f41b6）・今の値の補い（base c11c5493） |
| `docs/metal-raster-feature-query.md` | Metal の背後実装のポリゴンの点の塗り・保守的ラスタライズの問合せの値の試験（TASK-1190）の所在と、本リポの現状の事実・2 機能の行（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段 |
| `docs/metal-polygon-line-query.md` | Metal の背後実装のポリゴンの線描きの問合せの値（TASK-1189）の所在と、本リポの現状の事実・行（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段 |
| `docs/metal-shader-misc-feature-query.md` | Metal の背後実装の早い深度の試験・重心座標・頂点ごとの値の 3 機能の問合せの値（TASK-1166）の所在と、本リポの現状の事実・行（2/8〜4/8）・試験・段 |
| `docs/metal-texture-atomic.md` | Metal の背後実装のテクスチャの atomic の能力の行と作成（TASK-1951）の所在と、本リポの現状の事実 |
| `docs/metal-poll-lost.md` | Metal の背後実装の模擬のロストの後の `poll`・`poll_ex` の試験（TASK-593）の所在と、本リポの現状の事実・模擬のロストの後の `poll`・`poll_ex` の device の要る試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/metal-capability-insufficient.md` | Metal の背後実装の能力不足の模擬と能力の要求の照らし（TASK-176）の所在と、本リポの現状の事実・能力不足の模擬の device の要る試験（1/6）・compute のパイプラインの生成（2/6）・dispatch の当て直し（3/6）・描画のパイプラインの生成（4/6）・公開の口からの実の不足（5/6）・完了の条件の確かめ（6/6） |
| `docs/metal-error-values.md` | Metal の背後実装の能力の取得の失敗と確認済みの非対応の区別・診断・能力不足の照らす順（TASK-556）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/foreign-submit-token.md` | 別 device の `SubmitToken` の試験（TASK-353）の所在と本リポの現状・Metal の試験（1/6）・Vulkan の試験（2/6）・CUDA の試験（4/6）・完了の条件の確かめ（5/6） |
| `docs/foreign-submit-token-results.md` | 別 device の `SubmitToken` の Metal・Vulkan・CUDA の結果と戻り値の型、その完了の条件の確かめ（TASK-2937・TASK-2938・TASK-2939） |
| `docs/metal-device-drop.md` | Metal の背後実装の device の破棄（TASK-189）の所在と、本リポの現状の事実・`Drop` の待ちと記録先の破棄（1/4）・明示の破棄（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 075fb6da）・今の値の補い（TASK-189 の追加） |
| `docs/metal-allocate-sizes.md` | Metal の背後実装の確保と往復の大きさの試験（TASK-314）の所在と、本リポの現状の事実・確保と往復の大きさの試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/metal-allocate-limit.md` | Metal の背後実装の確保の上限と模擬の OOM の後の継続の試験（TASK-315）の所在と、本リポの現状の事実・上限の確保の device の要る試験（1/3）・模擬の OOM の後の継続の device の要る試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/metal-gpu-timing-lost.md` | Metal の背後実装の模擬のロストの後の `gpu_timing` の試験（TASK-596）の所在と、本リポの現状の事実・模擬のロストの後の `gpu_timing` の device の要る試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/metal-gpu-timing-dispatch.md` | Metal の背後実装の `dispatch_ex` を含む投入の `gpu_timing` の試験（TASK-596）の所在と、本リポの現状の事実・`dispatch_ex` を含む投入の `gpu_timing` の device の要る試験（3/4）・完了の条件の確かめ（4/4） |
| `docs/metal-upload-download.md` | Metal の背後実装の `upload`・`download_*` の用途の検査（TASK-316）の所在と、本リポの現状の事実・`upload`・`download_*` の用途の検査（1/3）・用途の検査の device の要る試験（2/3）・完了の条件の確かめ（3/3）・用途で拒むときの下位の API の呼び出し・今の値の補い（base 420345fa） |
| `docs/metal-buffer-copy-clear.md` | バッファのコピーとクリアの記録の操作と Metal の背後実装（TASK-610）の所在と、本リポの現状の事実・記録の操作の口（1/4）・Metal の記録と投入（2/4）・device の要る試験（3/4）・用途で拒むときの下位の API の呼び出し・完了の条件の確かめ（4/4）・今の値の補い（base 925c4f7）・今の値の補い（base 5b71dda）・今の値の補い（base fc164b7）・今の値の補い（base 420345fa） |
| `docs/metal-buffer-destroy.md` | バッファの明示の破棄 `MemoryOps::destroy` と Metal の背後実装（TASK-324）の所在・試験の名前・完了の条件の確かめ |
| `docs/metal-cache-key-fields.md` | Metal のキャッシュキーの function constant の値と版の欄の試験（TASK-502）の所在と、本リポの現状の事実・キャッシュキーの function constant の値と版の欄の試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/metal-metallib-repro.md` | Metal の metallib の作成の再現の試験（TASK-498）の所在・部品と直列の試験（1/4）・並行の試験（2/4） |
| `docs/metal-device-lost.md` | Metal の背後実装の模擬のロストの後の操作の拒否と作り直し（TASK-186）の所在と、本リポの現状の事実・ロストの後の操作の拒否（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base c1cf679）・今の値の補い（base 3ae802a0）・今の値の補い（base 78b65718）・ロストの後の解放の保留の回収（TASK-322）・門で止めた投入と完了の callback を残した明示の破棄（TASK-281）・完了の条件の確かめ（TASK-281 の 3/4）・今の値の補い（TASK-189 の追加） |
| `docs/metal-on-complete.md` | Metal の背後実装の完了の通知と検証の報告の受け口（TASK-595）の所在と、本リポの現状の事実・検証の報告の受け口の登録（1/3）・ロストの後の on_complete の device の要る試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/metal-download-async.md` | Metal の背後実装の `download_async`（TASK-318）の所在と、本リポの現状の事実・登録して戻る値とその場で呼ぶ値・配達の点・待ちの間の拒否と取り消し・破棄と `Drop` の値・試験の対応・確かめ方・段・完了の条件の確かめ（7/7） |
| `docs/metal-runtime-error.md` | Metal の背後実装の `simulate_runtime_error`（TASK-280）の所在と、本リポの現状の事実・device の要る試験（2/3）・完了の条件の確かめ（3/3）・回収の前後の値と失敗の記録（TASK-562）・失敗にした投入の `gpu_timing`（TASK-596）・完了の条件の確かめ（TASK-562 の 2/2） |
| `docs/metal-error-scope.md` | Metal の device でのエラーの範囲の試験（TASK-1451）の所在と、本リポの現状の事実・試験（2/4）・完了の条件の確かめ（4/4） |
| `docs/metal-recovery-record.md` | Metal の回復の可否の試験と試験の対応（TASK-282）の所在・場面ごとの試験の表・確かめ方・完了の条件の確かめ（TASK-282 の 5/6） |
| `docs/metal-fault-gate.md` | Metal の背後実装の試験用の門と遅延解放の試験（TASK-319）の所在と、本リポの現状の事実・門の仕込みと開け（1/4）・device の要る試験（2/4）・遅延解放の device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 6e269d6b） |
| `docs/metal-release-backlog.md` | Metal の背後実装の解放の保留の数・件数の上限・回収の点（TASK-320）の所在と、本リポの現状の事実・解放の保留の数（1/3）・件数の上限・上限を超える負荷・回収の点の device の要る試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/metal-submission-state.md` | Metal の背後実装の投入状態と資源の寿命（TASK-321）の所在と、本リポの現状の事実・device の要る試験 |
| `docs/metal-wait-blocking.md` | Metal の背後実装の `wait_blocking`（TASK-594）の所在と、本リポの現状の事実・待つ前の照らしと返す値（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段・今の値の補い（base 3ae802a0）・device 全体の確かめと待ち（TASK-1890） |
| `docs/metal-completion-failures.md` | Metal の背後実装の完了不明の模擬（TASK-279）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/metal-device-loss-detection.md` | Metal の背後実装の実際のデバイスロストの検出（TASK-192）の所在と、本リポの現状の事実・検出の判定と移し（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段 |
| `docs/metal-lost-pipeline.md` | Metal の背後実装のロストの後のパイプラインの生成とロストの理由（TASK-557）の所在と、本リポの現状の事実・ロストの後のパイプラインの生成と device の要る試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/metal-texture-create.md` | Metal の背後実装のテクスチャの作成と問い合わせ（TASK-385）の所在と、本リポの現状の事実・テクスチャの作成と作成の鍵（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・Apple の family の無い device の作成の鍵（4/4）・16 ビット正規化 6 形式の作成と提供する形式の集合（TASK-1316 の 1/4）・BC 14 形式の作成と BC の性質の捕捉（TASK-1319 の 1/4）・ETC2・EAC 10 形式と ASTC 42 通りの作成（TASK-1320 の 1/4）・`Depth32FloatStencil8` の作成と depth-stencil 5 形式の写し（TASK-1321 の 1/4）・描画先の用途とマルチサンプルの 3 つの鍵（TASK-1951） |
| `docs/metal-texture-destroy.md` | Metal の背後実装の描画先の破棄（TASK-387）の所在と、本リポの現状の事実・描画先の破棄の試験（1/5）・受け付けない handle の破棄の試験（2/5）・色と深度の組の破棄と識別子の払い出しの試験（3/5）・テクスチャの破棄の試験（4/5）・完了の条件の確かめ（5/5） |
| `docs/metal-texture-copy-spec.md` | Metal の背後実装のコピーの指定の写し（TASK-388）の所在と、本リポの現状の事実・コピーの指定の写し（1/4）・device の表を引く照らし（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4） |
| `docs/metal-texture-format-query.md` | Metal の背後実装の形式の鍵の問合せの値（TASK-1315）の所在と、本リポの現状の事実・段・主題ごとの頁への索引 |
| `docs/metal-texture-format-query-8bit.md` | 8 ビット系 15 形式の鍵の表（1/4）・15 鍵の値の device に触らない試験（2/4）・15 鍵の問合せと作成の device の要る試験（3/4）・完了の条件の確かめ（4/4） |
| `docs/metal-texture-format-query-32bit-packed.md` | 32 ビット系・詰め形式 13 形式の鍵の表・値の device に触らない試験・問合せと作成の device の要る試験・完了の条件の確かめ（TASK-1317） |
| `docs/metal-texture-format-query-16bit.md` | 16 ビット系 15 形式の鍵の表・値の device に触らない試験・問合せと作成の device の要る試験・完了の条件の確かめ（TASK-1316） |
| `docs/metal-texture-format-query-bc.md` | BC 14 形式の鍵の表・値の device に触らない試験・問合せと作成の device の要る試験・完了の条件の確かめ（TASK-1319） |
| `docs/metal-texture-format-query-etc2-eac-astc.md` | ETC2・EAC 10 形式と ASTC 42 組の鍵の表・値の device に触らない試験・問合せと作成の device の要る試験・完了の条件の確かめ（TASK-1320） |
| `docs/metal-texture-format-query-depth-stencil.md` | depth-stencil 5 形式の鍵の表・値の device に触らない試験・問合せと作成の device の要る試験・完了の条件の確かめ（TASK-1321） |
| `docs/metal-query-set.md` | Metal の背後実装の問合せの組の作成・破棄・周期（TASK-609）の所在と、本リポの現状の事実・動き・作らない形・確かめ方・タイムスタンプの書き込みと投入での標本（3/6）・問合せの結果の解決と確かめていない解決先の拒否（4/6）・device の要る試験（5/6）・完了の条件の確かめ（6/6） |
| `docs/cuda-device-request.md` | CUDA の背後実装の device の取得・診断・確保（TASK-160）の所在と、本リポの現状の事実・request の検査（1/5）・device の取得・診断・確保（2/5）・初期化の失敗の差し込み（3/5）・device の要る試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 1f31a93） |
| `docs/cuda-device-ownership.md` | CUDA の背後実装の device の所有形態の所在と、`Shared` の共有・`Imported` の context の取り込み（TASK-172） |
| `docs/cuda-request-no-fallback.md` | CUDA の背後実装の request の組み合わせの検査と、ほかの背後実装の provider を呼ばないことの試験（TASK-290）の所在と、本リポの現状の事実・組み合わせの検査の試験（1/3）・ほかの背後実装の provider を呼ばないことの試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/cuda-command-submit.md` | CUDA の背後実装の投入（TASK-604）の所在と、本リポの現状の事実・記録先の集合と submit（1/5）・投入の完了の問い合わせ（2/5）・複数の記録先の一括投入（3/5）・投入の device の要る試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 5b71dda）・今の値の補い（base 90b8b4e）・今の値の補い（base 25769d1）・今の値の補い（base 931ba492）・request で得た device の dispatch を含む投入の device の要る試験（6/7）・完了の条件の確かめ（7/7）・今の値の補い（TASK-191 の追加）・記録先を後で別のスレッドから投入する試験（TASK-628） |
| `docs/cuda-create-pipeline.md` | CUDA の背後実装のパイプラインの生成（TASK-803）の所在と、本リポの現状の事実・入力の分類と配置の検査（1/4）・NVRTC のコンパイルとパイプラインの表（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 85bc0dbc）・今の値の補い（base bfd3834b）・今の値の補い（base 931ba492）・今の値の補い（base afd723c） |
| `docs/cuda-buffer-pool.md` | CUDA の背後実装のバッファの再利用の一覧とゼロ化（TASK-340）の所在と、本リポの現状の事実・再利用の一覧とゼロ化（1/4）・境界の入力の試験（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 5b71dda）・今の値の補い（base 90b8b4e）・今の値の補い（base 931ba492）・今の値の補い（base 67dfc423） |
| `docs/cuda-allocate-limit.md` | CUDA の背後実装の確保の上限と模擬の OOM の後の継続の試験（TASK-341）の所在と、本リポの現状の事実・上限の確保の device の要る試験（2/6・3/6）・模擬の OOM の後の継続の device の要る試験（4/6・5/6）・段・完了の条件の確かめ（1/6） |
| `docs/cuda-capability-query.md` | CUDA の背後実装の能力の問合せ（TASK-175）の所在と、本リポの現状の事実・能力の表と問合せ（1/4）・能力の表の共通の規則の検査（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 2de25555）・今の値の補い（base 1f797625）・今の値の補い（base 1dcd7241）・今の値の補い（base 70e0edd8）・今の値の補い（base 0619894）・今の値の補い（base 743844ce）・今の値の補い（base f7f6efc4）・今の値の補い（base ef3fa140）・今の値の補い（base 46adb51c）・今の値の補い（TASK-1826） |
| `docs/cuda-capability-probe.md` | CUDA の背後実装の能力の問合せの probe（TASK-184）の所在と、本リポの現状の事実・登録の表と S3 を返す規則（1/4）・request の中の probe と接続（2/4）・device の試験（3/4）・完了の条件の確かめ |
| `docs/cuda-capability-list.md` | CUDA の背後実装の能力の一覧・形式単位・表示先の鍵・上限（TASK-181）の所在と、本リポの現状の事実・能力の一覧・形式単位・表示先の鍵の試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/cuda-decision-policies.md` | CUDA の能力の問合せの結果を決定表と 2 つの利用コードの模擬へ流す試験（TASK-1365）の所在と、本リポの現状の事実・能力の問合せの結果を利用コードの模擬へ流す試験（2/3）・段 |
| `docs/cuda-ext-accessors.md` | CUDA の背後実装の拡張アクセサ（TASK-197）の所在と、本リポの現状の事実・物理 GPU の識別子（1/4）・相互運用と故障の差し込みの口（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 788d89a）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 283f144）・今の値の補い（base 6e269d6）・成果物の検査の口（5/5）・段（5/5）・今の値の補い（base e56c74a）・今の値の補い（base 2ff141a） |
| `docs/cuda-import-semaphore-timeline.md` | CUDA の背後実装の timeline semaphore の取り込みの照らし（TASK-727）の所在と、本リポの現状の事実・ハンドルの照らしと試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/cuda-simulated-device-lost.md` | CUDA の背後実装の模擬のロスト（TASK-2934）の所在と、本リポの現状の事実・世代の読み方と `free` の照合（1/4）・模擬のロスト（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 283f144）・今の値の補い（base 931ba492） |
| `docs/cuda-profile-returns.md` | CUDA の背後実装の `CpuOnly`・`Graphics` の要求と鍵の一覧の外の機能 ID の返し（TASK-169）の所在と、本リポの現状の事実・プロファイルと所有形態の組の拒否と一覧の外の機能 ID（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/cuda-device-drop.md` | CUDA の背後実装の device の破棄（TASK-191）の所在と、本リポの現状の事実・device の明示の破棄の口（1/5）・`Drop` の同期と解放（2/5）・明示の破棄（3/5）・device の要る試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 70ab958）・今の値の補い（TASK-191 の追加） |
| `docs/cuda-device-reach.md` | CUDA の背後実装の device の口の到達（TASK-166）の所在と、本リポの現状の事実・compute の口（1/3）・確保と記録先の作成の device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 70ab958） |
| `docs/cuda-create-pipeline-checked.md` | CUDA の背後実装の宣言を照らしてからのパイプラインの生成（TASK-457）の所在と、本リポの現状の事実・宣言を照らしてから作る口（1/4）・次元数の照らしと作成の失敗の受け渡し（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 85bc0dbc）・PTX の入力で宣言の照らしを通る device の要る試験（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base 8da468ea） |
| `docs/cuda-declared-param-check.md` | CUDA の背後実装の宣言とカーネルの仮引数の照らし（TASK-458）の所在と、本リポの現状の事実・宣言と仮引数の数・大きさの照らし（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・`Ptx` の入力の C1・C3 の拒否の device の要る試験（4/4） |
| `docs/cuda-upload-download.md` | CUDA の背後実装の upload・download_blocking の用途と範囲の検査（TASK-342）の所在と、本リポの現状の事実・用途の検査（1/4）・境界の入力の試験（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・読み戻しの待ちの間の拒否（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base e301ebdd） |
| `docs/cuda-on-complete.md` | CUDA の背後実装の完了の通知と検証の報告の受け口（TASK-607）の所在と、本リポの現状の事実・検証の報告の受け口の登録（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・門で止めた投入に登録した callback の device の要る試験（4/5）・完了の条件の確かめ（5/5） |
| `docs/cuda-fault-gate.md` | CUDA の背後実装の試験用の門（TASK-345）の所在と、本リポの現状の事実・門の仕込みと開け（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・解放の保留の数（4/6）・解放の保留の数の device の要る試験（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base 931ba492） |
| `docs/cuda-copy-clear.md` | CUDA の背後実装のバッファのコピーとクリアの記録（TASK-624）の所在と、本リポの現状の事実・記録と投入と解放の保留（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 25769d1）・今の値の補い（base b1acf99） |
| `docs/cuda-query-set.md` | CUDA の背後実装の問合せの組（TASK-623）の所在と、本リポの現状の事実・作成・破棄・種類・個数・周期と基準の event（1/6）・タイムスタンプの書き込みの記録と投入での積み込み（2/6）・問合せの結果の解決と確かめていない解決先の拒否（3/6）・`gpu_timing` の event の時刻（4/6）・device の要る試験（5/6）・完了の条件の確かめ（6/6） |
| `docs/cuda-gpu-timing.md` | CUDA の背後実装の `gpu_timing` の返しを device で照らす試験（TASK-608）の所在と、本リポの現状の事実・試験と対応の頁（1/2）・完了の条件の確かめ（2/2） |
| `docs/cuda-completion-failures.md` | CUDA の背後実装の完了不明の模擬（TASK-292）の所在と、本リポの現状の事実・device の要る試験（2/8・3/8）・実装の側の rustdoc（5/8） |
| `docs/cuda-wait-blocking.md` | CUDA の背後実装の `wait_blocking`（TASK-606）の所在と、本リポの現状の事実・待つ前の照らしと待ちの部品（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・完了を確かめられなかった投入のバッファの保留（4/5）・完了の条件の確かめ（5/5） |
| `docs/cuda-device-wide-wait.md` | CUDA の背後実装の device 全体の完了の確かめと待ち（TASK-1892）の所在・値・試験 |
| `docs/cuda-download-async.md` | CUDA の背後実装の `download_async`（TASK-344）の所在と、本リポの現状の事実・呼び出しの時点の値・駆動の点・待ちの間の拒否と取り消し・破棄と `Drop` の値・試験 |
| `docs/cuda-download-async-completion.md` | CUDA の背後実装の `download_async`（TASK-344）の完了の条件の確かめ |
| `docs/cuda-poll.md` | CUDA の背後実装の `poll`・`poll_ex`（TASK-605）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/cuda-release-backlog.md` | CUDA の背後実装の解放の保留の数・ゼロ化の完了待ち・回収の点（TASK-346）の所在と、本リポの現状の事実・device の要る試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・門で止めた投入の device の要る試験（4/4） |
| `docs/cuda-driver-minimum.md` | CUDA の背後実装が device を作る driver の版の下限の所在と、本リポの現状の事実・版の下限の確かめ（2/6）・device の要る試験（4/6）・完了の条件の確かめ（6/6）（TASK-1497） |
| `docs/cuda-removed-api-check.md` | CUDA Toolkit で無くなる名前がソースに無いことと、古い compute capability の問合せの値の確かめの所在・無くなる名前が無いことの試験（2/4）・古い compute capability の問合せの値（3/4）・完了の条件の確かめ（4/4）（TASK-1498） |
| `docs/cuda-buffer-destroy.md` | CUDA の背後実装のバッファの明示の破棄の内部の入口（TASK-350）の所在と、本リポの現状の事実・手放しの行き先と次の一歩・破棄したバッファの扱いの device の要る試験（2/4）・使用中のバッファの破棄と `free` との違いの device の要る試験（3/4）・完了の条件の確かめ（4/4）・共通の口を通す試験 |
| `docs/cuda-zeroing-observation.md` | CUDA のゼロ化の完了待ちの数を読む試験（TASK-563）の所在と、本リポの現状の事実・所在・数える量・数える点・出力の行・device に触らない試験・device の要る試験・event に終わったかを聞く試験・確かめ方 |
| `docs/cuda-residency.md` | CUDA の背後実装の常駐の操作（TASK-1826）の所在と、本リポの現状の事実・操作の返す値・問合せの返す値・試験・確かめ（2/2） |
| `docs/cuda-handle-check.md` | CUDA の背後実装のハンドルの検証と `free` の無視（TASK-343）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/cuda-create-pipeline-ptx.md` | CUDA の背後実装の PTX の入力のパイプラインの生成（TASK-804）の所在と、本リポの現状の事実・PTX の入力の受け付けと NVRTC の呼び出し口（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 3dd568de） |
| `docs/cuda-lost-release.md` | CUDA の背後実装の模擬のロストの後の解放の保留と回収（TASK-348）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2）・device の要る試験の強め（3/4）・完了の条件の確かめ（4/4）・3/4 の経過の照らしの点の補い |
| `docs/cuda-error-mapping.md` | CUDA の背後実装のエラーの写し方（TASK-291）の所在と、本リポの現状の事実・受け付けない入力の理由と失敗の写し（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base f3990c4c）・今の値の補い（base 931ba492） |
| `docs/cuda-error-values.md` | CUDA の背後実装の能力の取得の失敗と確認済みの非対応の区別（TASK-560）の所在と、本リポの現状の事実・device の要る試験（3/4）・段 |
| `docs/cuda-dispatch-record.md` | CUDA の背後実装の dispatch の記録と投入（TASK-805）の所在と、本リポの現状の事実・記録の時点の照らしと投入の門（1/4）・カーネルの起動と仮引数の照らし（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base e57d795）・パイプラインの出どころの印（TASK-2970 の 1/8） |
| `docs/cuda-dispatch-check.md` | CUDA の背後実装の dispatch の記録時の照らし（TASK-806）の所在と、本リポの現状の事実・dispatch_dims の 0 と上限の照らし（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base e57d795） |
| `docs/cuda-dispatch-usage.md` | CUDA の dispatch の束縛の用途の検査（TASK-1812）の所在と、本リポの現状の事実・束縛の用途の照らし（1/4）・段・用途の申告と申告のない操作の拒否の device の要る試験（2/4）・`UNIFORM` を申告したバッファをカーネルの引数で渡す device の要る試験（3/4）・完了の条件の確かめ（4/4） |
| `docs/cuda-dispatch-handle-check.md` | CUDA の背後実装の dispatch に渡すハンドルの拒否の試験（TASK-456）の所在と、本リポの現状の事実・現状と前提の確認（1/4）・device の要る試験（2/4・3/4）・完了の条件の確かめ（4/4）・段 |
| `docs/cuda-compute-rejections.md` | CUDA の背後実装のロスト・能力不足・取り違えの後の compute の操作の試験の対応（TASK-814）の所在・試験と入力の対応・確かめ方・完了の条件の確かめ（2/2） |
| `docs/cuda-device-lost.md` | CUDA の背後実装の模擬のロストの後の操作の拒否と作り直し（TASK-188）の所在と、本リポの現状の事実・ロストの後の操作の拒否（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・device の要る試験の強め（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 931ba492） |
| `docs/cuda-lost-pipeline.md` | CUDA の背後実装の模擬のロストの後のパイプラインの生成とロストの理由（TASK-561）の所在と、本リポの現状の事実・ロストの後のパイプラインの生成と device の要る試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/cuda-sticky-error.md` | CUDA の背後実装の sticky error を受けたときのロストへの移し（TASK-194）の所在と、本リポの現状の事実・sticky error の判定とロストへの移し（1/2）・完了の条件の確かめ（2/2） |
| `docs/cuda-sticky-buffer.md` | CUDA の背後実装の sticky error の差し込みの後のバッファの操作の試験の対応（TASK-564）の所在と、本リポの現状の事実・試験と入力の対応・完了の条件の確かめ（3/3） |
| `docs/cuda-error-scope.md` | CUDA の device でのエラーの範囲の試験（TASK-1453）の所在と、本リポの現状の事実・試験（2/4）・完了の条件の確かめ（4/4） |
| `docs/cuda-recovery.md` | CUDA の背後実装の誤りの後・ロストの後・実行時エラーの後の継続（TASK-294）の所在と、本リポの現状の事実・device の要る試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/cuda-capability-insufficient.md` | CUDA の背後実装の能力不足の模擬（TASK-178）の所在と、本リポの現状の事実・能力不足の模擬の device の要る試験（1/2）・完了の条件の確かめ（2/2）・パイプラインの生成の能力の要求の照らし（3/5）・dispatch の記録の当て直し（4/5）・完了の条件の確かめ（5/5）・段（3/5〜5/5）・今の値の補い（base 7cb3d6eb）・device が持たない機能を使う入力の生成（6/7）・完了の条件の確かめ（7/7）・段（6/7・7/7） |
| `docs/cuda-capability-insufficient-checks.md` | CUDA の背後実装の能力不足の模擬（TASK-178）の完了の条件の確かめ（5/5）の記録 |
| `docs/cuda-ptx-run.md` | CUDA の背後実装の `Ptx` の入力のパイプラインの投入（TASK-524）の所在と、本リポの現状の事実・`Ptx` の入力のパイプラインの投入の device の要る試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 82eda4fd） |
| `docs/cuda-coopmat-gemm.md` | CUDA の協調行列の GEMM の試験（TASK-88）の所在と、本リポの現状の事実・入力と参照（1/5）・確かめ方 |
| `docs/cuda-ptx-signed-zero-run.md` | CUDA の `Ptx` の経路の -0.0 の追加入力（TASK-981）の所在と本リポの現状・試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/cuda-submission-state.md` | CUDA の背後実装の投入状態と資源の寿命（TASK-347）の所在と、本リポの現状の事実・投入状態と資源の寿命の device の要る試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/cuda-cudac-flow.md` | CUDA の背後実装の `CudaC` の入力のフローの投入（TASK-525）の所在と、本リポの現状の事実・`CudaC` の入力のフローの device の要る試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/cuda-native-kernels.md` | CUDA の N のカーネル 4 入口と投入（TASK-952）の所在・入口と束縛・動き・確かめ方・G のカーネル 4 入口（2/4）・出力の形の試験（3/4）・完了の条件の確かめ（4/4）・照らした結果（8 入口） |
| `docs/complex-ops.md` | TASK-2803 の複素数の演算で使う型・CPU 参照・引数の検査と、CUDA の同梱のカーネルの作り方の現状 |
| `docs/native-function.md` | 作ったパイプラインの中身を利用者に見せる口（TASK-542）の所在と動き・背後実装によらない部品（2/4） |
| `docs/cuda-native-ptx-search.md` | CUDA の N・G の 8 入口の PTX の検索の対応表と期待の判定（TASK-956）の所在・対応表・判定・結果の行・試験（2/4）・NVRTC が出した PTX を検索する device の要る試験（3/4）・完了の条件の確かめ（4/4） |
| `docs/cuda-cudac-options.md` | CUDA の背後実装のオプション付きの CUDA C（TASK-526）の所在と、本リポの現状の事実・渡す列・キー・拒否の値・試験・確かめ方・段 |
| `docs/cuda-cudac-defines.md` | CUDA C の入力の定数の定義（TASK-1679）の所在と、本リポの現状の事実・渡す列・値の字句・拒否の値・試験・確かめ方・段 |
| `docs/cuda-wgsl-input.md` | CUDA の背後実装の WGSL の入力（TASK-537）の所在と本リポの現状・段の順と失敗の値・仮引数の約束と投入の照らし・診断・試験の一覧と件数・確かめ方・段 |
| `docs/cuda-wgsl-input-check.md` | CUDA の背後実装の WGSL の入力（TASK-537）の 4/4 の確かめの記録 |
| `docs/cuda-fandhe-ai-kernels.md` | CUDA の文字列リテラルのカーネルの取り出しと実行の試験（TASK-527）の所在・外から渡す入力・取り出しと照らし・試験・出力の行・確かめ方・段 |
| `docs/cuda-multi-dispatch-submit.md` | CUDA で同じカーネルを N 回記録して 1 回で投入する試験（TASK-639）の所在と、本リポの現状の事実・CUDA C のカーネルと CPU の参照（1/4）・N=1 と N=8 の device の要る試験（2/4）・N を増やす device の要る試験（3/4）・完了の条件の確かめ（4/4） |
| `docs/cuda-lost-reason.md` | CUDA の背後実装の明示の破棄と模擬のロストの通知の理由（TASK-293）の所在と、本リポの現状の事実・通知の理由の device の要る試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（TASK-191 の追加） |
| `docs/cuda-pipeline-cache-key.md` | CUDA の背後実装のパイプラインのキャッシュキー（TASK-538）の所在と、本リポの現状の事実・版の問合せの保持とキーの組み立て（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・`Ptx` の `options_hash`（4/4） |
| `docs/cuda-kernel-params.md` | CUDA の背後実装のカーネルの仮引数の位置と大きさの取り出し（TASK-532）の所在と、本リポの現状の事実・仮引数の位置と大きさの取り出し（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/cuda-ptx-reproduce.md` | CUDA の背後実装の PTX の再現の測定（TASK-536）の所在と、本リポの現状の事実・NVRTC を直接呼ぶ経路の再現の試験（1/2）・契約の `CudaC` の経路の試験（2/2） |
| `docs/cuda-vulkan-external-memory-query.md` | CUDA の背後実装の Vulkan 専用の外部メモリの機能の問合せの値（TASK-1227）の所在と、本リポの現状の事実・外部メモリの 3 機能の行（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 1f797625）・表示の時刻の行・今の値の補い（base 1dcd7241）・今の値の補い（base ef3fa140） |
| `docs/cuda-raster-blend-feature-query.md` | CUDA の背後実装のラスタライズ・ブレンドの 5 機能の問合せの値（TASK-1193）の所在と、本リポの現状の事実・5 機能の行（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/cuda-shader-misc-feature-query.md` | CUDA の背後実装の shader-misc の 6 機能の問合せの値（TASK-1170）の所在と、本リポの現状の事実・6 機能の行（1/6〜3/6）・device に触らない試験・volatile のカーネルを実行する device の要る試験（4/6）・6 機能の問合せの値を device で読む試験（5/6）・完了の条件の確かめ（6/6）・今の値の補い（`FEATURE_MEMORY_DECORATION_COHERENT` の行・7/7） |
| `docs/cuda-subgroup-feature-query.md` | CUDA の背後実装の subgroup の 3 機能の問合せの値（TASK-1135）の所在と、本リポの現状の事実・3 機能の行（1/6〜2/6）・device に触らない試験・warp 組み込み関数のカーネルを実行する device の要る試験（4/6）・3 機能の問合せの値を device で読む試験（5/6）・完了の条件の確かめ（6/6） |
| `docs/cuda-vendor-table-query.md` | CUDA の背後実装の資料を根拠にする能力の値（TASK-146）の所在と、本リポの現状の事実・資料を根拠にする行（3/6）・device に触らない試験（5/6） |
| `docs/cuda-surface-query.md` | CUDA の背後実装の表示先の鍵の非対応の返し（TASK-203）の所在と本リポの現状・表示先の鍵の値と試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/cuda-texture-attachment-query.md` | CUDA の背後実装の描画先のテクスチャの 3 つの鍵の値（TASK-1979）の所在と本リポの現状・3 つの鍵の値と試験（1/2）・確かめ（2/2） |
| `docs/metal-broken-artifact.md` | 壊した binary archive・metallib の読み込みの観察（TASK-500）の所在と、本リポの現状の事実・壊し方・行の書式・`Reading` の純粋な部品（1/4）・binary archive の device の要る試験（2/4）・metallib の device の要る試験（3/4） |
| `docs/metal-cache-check.md` | Metal の成果物キャッシュの照らしの試験（TASK-503）の所在と、本リポの現状の事実・試験の枠と device に触らない部品（1/8）・archive の破損の拒否と作り直し（2/8）・archive のキーの 3 欄の書き換えの拒否と作り直し（3/8）・数学モードの変更の拒否と取り違えの無さ（4/8）・options_hash から数学モードを落とした組み立ての対照（5/8）・metallib の経路（6/8）・完了の条件の確かめ（7/8） |
| `docs/cuda-cache-check.md` | CUDA の背後実装の成果物キャッシュの照合（TASK-539）の所在と、本リポの現状の事実・成果物キャッシュの照合の device の要る試験（1/2）・完了の条件の確かめ（2/2）・driver の compute cache と能力の問合せ（TASK-540） |
| `docs/cuda-dispatch-extents.md` | CUDA の背後実装の dispatch の `offset` と定数の合計の照らし（TASK-454）の所在と、本リポの現状の事実・`offset` と定数の合計の照らし（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/cuda-empty-constant-offset.md` | CUDA の `dispatch_ex` の空の定数と `offset` の拒否の試験の対応（TASK-813）の所在と、本リポの現状の事実・試験と入力の対応（2/3）・完了の条件の確かめ（3/3） |
| `docs/cuda-texture-create.md` | CUDA の背後実装のテクスチャの作成（TASK-409）の所在と、本リポの現状の事実・テクスチャの作成と破棄と作成の鍵（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/cuda-dispatch-checked.md` | CUDA の背後実装の `dispatch_checked` の宣言の照らしと `dispatch_ex` の呼び出しの数の試験（TASK-533）の所在と、本リポの現状の事実・`dispatch_ex` を数える包みと GEMM の M=0 の宣言の試験（1/2）・C5・C6・C7・C8 のあふれの違反の試験（2/2） |
| `docs/cuda-dispatch-operand-check.md` | CUDA の背後実装の dispatch の宣言の照らしの device の要る試験（TASK-459）の所在と、本リポの現状の事実・容量不足の C4 と上限の C8 の試験（1/3）・存在しないハンドルを束縛した M=0 と C5〜C8 のあふれの試験（2/3）・完了の条件の確かめ（3/3）・組を作る操作と使う操作の試験（補い 1/1） |
| `docs/cuda-checked-entry-record.md` | CUDA の `create_pipeline_checked`・`create_pipeline_checked_with_requirements`・`dispatch_checked` の入口の入力と試験の対応（TASK-812）の所在・入口ごとの入力と試験の対応（4/6）・完了の条件の確かめ（6/6） |
| `docs/cuda-entry-precheck.md` | CUDA の背後実装の入口名の事前検査（TASK-530）の所在と、本リポの現状の事実・判定の規則・拒否の値・試験・失敗の入力ごとの値の device の要る試験（3/4）・完了の条件の確かめ（4/4）・段 |
| `docs/vulkan-device-request.md` | Vulkan の背後実装の device の取得・診断（TASK-159）の所在と、本リポの現状の事実・request の検査（1/5）・device の取得と診断（2/5）・初期化の失敗の差し込み（3/5）・device の要る試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 048a922c）・今の値の補い（base 6c0ebb63）・今の値の補い（base b57d039）・今の値の補い（base 9f0e958）・今の値の補い（base 652158d）・今の値の補い（base 3fa3b4d）・今の値の補い（base a39582f）・今の値の補い（base 370c0e4）・今の値の補い（base fc164b7）・今の値の補い（base 420345fa）・今の値の補い（base 5ac58233） |
| `docs/vulkan-command-submit.md` | Vulkan の背後実装の投入（TASK-598）の所在と、本リポの現状の事実・記録先の集合と submit（1/5）・投入の完了の問い合わせ（2/5）・複数の記録先の一括投入（3/5）・投入の device の要る試験（4/5）・完了の条件の確かめ（5/5）・段・今の値の補い（base 3fa3b4d）・今の値の補い（base 370c0e4）・今の値の補い（base fc164b7）・今の値の補い（base 8da468ea）・今の値の補い（base 5ac58233）・今の値の補い（base eae6f9e4b） |
| `docs/vulkan-request-no-fallback.md` | Vulkan の背後実装の request の組み合わせの検査と、ほかの背後実装の provider を呼ばないことの試験（TASK-284）の所在と、本リポの現状の事実・組み合わせの検査の試験（1/3）・ほかの背後実装の provider を呼ばないことの試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 420345fa） |
| `docs/vulkan-profile-returns.md` | Vulkan の背後実装の `CpuOnly` の要求と鍵の一覧の外の機能 ID の返し（TASK-168）の所在と、本リポの現状の事実・`CpuOnly` の拒否と一覧の外の機能 ID（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/vulkan-device-ownership.md` | Vulkan の背後実装の device の所有形態の所在と、`Shared` の共有（TASK-171） |
| `docs/vulkan-capability-query.md` | Vulkan の背後実装の能力の問合せ（TASK-174）の所在と、本リポの現状の事実・能力の表と問合せ（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base a39582f）・今の値の補い（base 23664f95） |
| `docs/vulkan-capability-list.md` | Vulkan の背後実装の能力の一覧・形式単位・表示先の鍵・上限（TASK-180）の所在と、本リポの現状の事実・表示先の鍵の行とテクスチャの大きさの上限（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段 |
| `docs/vulkan-compute-extension-capability.md` | Vulkan の背後実装の compute の拡張の鍵の問合せの値（TASK-2061）の所在と、本リポの現状の事実・鍵ごとの結果・対応するテスト・確かめ方 |
| `docs/vulkan-address-mode-query.md` | Vulkan の背後実装のアドレスモードの 2 機能の問合せの値（TASK-1196）の所在と、本リポの現状の事実・2 機能の行（1/2）・device の要る試験（1/2）・サンプラーの作成との整合の試験（2/2）・完了の条件の確かめ（2/2）・段 |
| `docs/vulkan-decision-policies.md` | Vulkan の能力の問合せの結果を決定表と 2 つの利用コードの模擬へ流す試験（TASK-1364）の所在と、本リポの現状の事実・能力の問合せの結果を利用コードの模擬へ流す試験（2/3）・段 |
| `docs/vulkan-buffer-pool.md` | Vulkan の背後実装のバッファの確保・再利用の一覧・ゼロ化（TASK-327）の所在と、本リポの現状の事実・確保の上限・確保・ゼロ化・再利用の一覧（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base fc164b7）・今の値の補い（base 420345fa）・今の値の補い（メモリ型の選び） |
| `docs/vulkan-allocate-limit.md` | Vulkan の背後実装の確保の上限と模擬の OOM の後の継続の試験（TASK-328）の所在と、本リポの現状の事実・上限の確保の device の要る試験（1/3）・模擬の OOM の後の継続の device の要る試験（2/3）・完了の条件の確かめ（3/3）・段 |
| `docs/vulkan-upload-download.md` | Vulkan の背後実装の upload・download_blocking の範囲とあふれの検査（TASK-329）の所在と、本リポの現状の事実・境界の入力の試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base fc164b7） |
| `docs/vulkan-download-async.md` | Vulkan の背後実装の `download_async`（TASK-331）の所在と、呼び出しの時点・配達の点・待つ間の拒否と取り消し・破棄・確かめ方 |
| `docs/vulkan-handle-check.md` | Vulkan の背後実装のハンドルの検証と free の無視（TASK-330）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base fc164b7） |
| `docs/vulkan-simulated-device-lost.md` | Vulkan の背後実装の模擬のロスト（TASK-2933）の所在と、本リポの現状の事実・世代の読み方（1/4）・模擬のロスト（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 3ae802a）・今の値の補い（base 8da468ea） |
| `docs/vulkan-device-lost.md` | Vulkan の背後実装の模擬のロストの後の操作の拒否と作り直し（TASK-187）の所在と、本リポの現状の事実・ロストの後の操作の拒否（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段・今の値の補い（base 8da468ea）・今の値の補い（base 420345fa）・既存の試験との照合（TASK-335 の 1/4）・ロストの後の free の遅延解放の試験（TASK-335 の 2/4） |
| `docs/vulkan-fault-gate.md` | Vulkan の背後実装の試験用の門（TASK-332）の所在と、本リポの現状の事実・門の仕込みと開け（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・解放の保留の数（4/6）・解放の保留の数の device の要る試験（5/6）・完了の条件の確かめ（6/6） |
| `docs/vulkan-poll.md` | Vulkan の背後実装の `poll`・`poll_ex`（TASK-599）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2） |
| `docs/vulkan-on-complete.md` | Vulkan の背後実装の `on_complete`（TASK-601）の所在と、本リポの現状の事実・登録と駆動・ロストの後と `Drop`・検証の報告の受け口・試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/vulkan-wait-blocking.md` | Vulkan の背後実装の `wait_blocking`（TASK-600）の所在と、本リポの現状の事実・待つ前の照らしと待ちの部品（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段・今の値の補い（base 8da468ea）・device 全体の確かめと待ち（TASK-1891） |
| `docs/vulkan-copy-clear.md` | Vulkan の背後実装のバッファのコピーとクリアの記録（TASK-618）の所在と、本リポの現状の事実・記録と投入と解放の保留（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段 |
| `docs/vulkan-device-loss-detection.md` | Vulkan の背後実装の実際のデバイスロストの検出（TASK-193）の所在と、本リポの現状の事実・検出の判定と移し（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段 |
| `docs/vulkan-release-backlog.md` | Vulkan の背後実装の解放の保留の数・投入済みの表の件数・回収の点（TASK-333）の所在と、本リポの現状の事実・device の要る試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段・門で止めた投入の device の要る試験（4/4） |
| `docs/vulkan-buffer-destroy.md` | Vulkan の背後実装のバッファの明示の破棄（TASK-337）の所在と、本リポの現状の事実・内部の入口と手放しの行き先（1/4）・破棄したバッファの扱いの device の要る試験（2/4）・使用中のバッファの破棄と `free` との違いの device の要る試験（3/4）・完了の条件の確かめ（4/4） |
| `docs/vulkan-submission-state.md` | Vulkan の背後実装の投入状態と資源の寿命（TASK-334）の所在と、本リポの現状の事実・投入状態の試験の枠と Timeout の後の保留（1/6）・門を開けた後の Complete と回収（2/6）・poll_ex の間の保全（3/6）・submit しない記録先の破棄（4/6）・完了の条件の確かめ（6/6）・段 |
| `docs/vulkan-offscreen-target.md` | Vulkan の背後実装の描画先の作成（TASK-393）の所在と、本リポの現状の事実・描画先の作成と破棄（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段 |
| `docs/vulkan-offscreen-sizes.md` | Vulkan の背後実装の `Rgba8Unorm` の描画先の大きさの作成の試験（TASK-396）の所在と、本リポの現状の事実・試験（1/2）・確かめ方・完了の条件の確かめ（2/2） |
| `docs/vulkan-offscreen-checks.md` | Vulkan の背後実装の描画先の作成の入力の検査と失敗の値の試験（TASK-397）の所在と、本リポの現状の事実・試験（1/4）・試験（2/4）・試験（3/4）・確かめ方・完了の条件の確かめ（4/4） |
| `docs/vulkan-offscreen-lost.md` | Vulkan の背後実装の模擬のロストの後の描画先の作成（TASK-398）の所在と、本リポの現状の事実・所在・ロストの後の作成の返す値（1/2）・確かめ方・段・完了の条件の確かめ（2/2） |
| `docs/vulkan-sampler-create.md` | Vulkan の背後実装のサンプラーの作成（TASK-404）の所在と、本リポの現状の事実・作成で照らす順と返す値（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 0970f0ec） |
| `docs/vulkan-create-pipeline.md` | Vulkan の背後実装の compute の口と compute パイプラインの生成の門（TASK-790）の所在と、照らす順と返す値・問合せの値・試験 |
| `docs/vulkan-pipeline-cache-key.md` | Vulkan の背後実装のパイプラインのキャッシュキー（TASK-519）の所在と、本リポの現状の事実・キーの欄・device に触らない試験・device の要る試験 |
| `docs/vulkan-create-pipeline-checked.md` | Vulkan の `create_pipeline_checked` の引数の宣言の照らし（TASK-447）の所在と動き・試験・完了の条件の確かめ（4/4） |
| `docs/vulkan-render-pipeline.md` | Vulkan の背後実装の描画パイプラインの生成の照らし（TASK-871）の所在と、照らす順と返す値・門の表の語の列・作る物と状態・下位の失敗・試験・完了の条件の確かめ（5/6） |
| `docs/vulkan-dispatch-record.md` | Vulkan の背後実装の dispatch の記録の照らし・投入の計画・記述子セットの管理（TASK-791）の所在と、照らす順と返す値・試験・パイプラインの出どころの印（TASK-2969 の 1/9）・開いた記録先どうしで 1 つのパイプラインを使う試験（TASK-444） |
| `docs/vulkan-dispatch-ranges.md` | Vulkan の背後実装の dispatch が触る範囲の照らし（TASK-2797）の所在と、本リポの現状の事実・返る値・行を足すときの条件・対応するテスト |
| `docs/vulkan-query-set.md` | Vulkan の背後実装の問合せの組（TASK-616）の所在と、本リポの現状の事実・作成で照らす順と返す値・タイムスタンプの書き込みと投入の動き・問合せの結果の解決と確かめていない解決先の拒否・device の要る試験（4/5）・完了の条件の確かめ（5/5） |
| `docs/vulkan-render-encoder.md` | Vulkan の背後実装の描画の記録先の作成（TASK-872）の所在と、照らす順と返す値・作る記録先・記録先の破棄・使う操作・device に触らない試験・device の要る試験・完了の条件の確かめ（6/6）・描画の記録と完了の条件の確かめ（TASK-873） |
| `docs/vulkan-render-draw-slots.md` | Vulkan の背後実装の描画の slots の照らし（TASK-450）の関数・文と順・呼ぶ場所・単体試験・device の要る試験 |
| `docs/vulkan-render-submit.md` | Vulkan の背後実装の描画の投入（TASK-874）の所在と、`submit_render` の照らす順と返す値・描画先の手放し・記述子セットの使い回し・完了の条件の確かめ |
| `docs/vulkan-target-copy.md` | Vulkan の背後実装の描画先からバッファへの写し（TASK-603）の所在と、本リポの現状の事実・照らす順・投入の時の動き・描画先の中身・device の要る試験・完了の条件の確かめ |
| `docs/vulkan-texture-format-query.md` | Vulkan の背後実装のテクスチャの形式の鍵の値（TASK-1322）の所在と、本リポの現状の事実・捕捉と 8 ビット系 15 行の値・8 ビット系 15 鍵の問合せと作成の device の要る試験（4/6）・完了の条件の確かめ（6/6） |
| `docs/vulkan-texture-format-query-16-32-bit.md` | 16 ビット系 15 形式の行（TASK-1323 の 1/4）・16 ビット系 15 鍵の値の試験（TASK-1323 の 2/4）・完了の条件の確かめ（TASK-1323 の 4/4）・32 ビット系・詰め形式 13 形式の行（TASK-1324 の 2/6）・32 ビット系・詰め形式 13 鍵の値の device に触らない試験（TASK-1324 の 3/6）・32 ビット系・詰め形式 13 鍵の問合せと作成の device の要る試験（TASK-1324 の 4/6）・完了の条件の確かめ（TASK-1324 の 6/6） |
| `docs/vulkan-texture-format-query-compressed.md` | BC 系 14 形式の行と機能の有効化（TASK-1326 の 1/4）・BC 系 14 鍵の値の試験（TASK-1326 の 2/4）・完了の条件の確かめ（BC 系）・ETC2・EAC 10 形式と ASTC の LDR 28 鍵の行と機能の有効化（TASK-1327 の 2/6）・ASTC の Hdr 14 鍵の行と機能の有効化（TASK-1327 の 3/6）・ETC2・EAC・ASTC の値の試験（TASK-1327 の 4/6）・完了の条件の確かめ（ETC2・EAC・ASTC） |
| `docs/vulkan-texture-format-query-wide-planar.md` | `R64Uint` の行と機能の有効化（TASK-1325 の 2/6）・`NV12`・`P010` の行と機能の有効化（TASK-1325 の 3/6）・`R64Uint`・`NV12`・`P010` の値の試験（TASK-1325 の 4/6）・完了の条件の確かめ（TASK-1325 の 6/6） |
| `docs/vulkan-texture-format-query-depth-stencil.md` | 深度・ステンシル 5 形式の行と形式の選び（TASK-1328 の 2/6）・選んだ形式でのテクスチャの作成（TASK-1328 の 3/6）・深度・ステンシルの問合せと作成の試験（TASK-1328 の 4/6）・完了の条件の確かめ（TASK-1328 の 6/6） |
| `docs/vulkan-texture-create.md` | Vulkan の背後実装のテクスチャの作成（TASK-400）の所在と、本リポの現状の事実・テクスチャの作成と作成の鍵（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・描画先の用途とマルチサンプルの 3 つの鍵 |
| `docs/vulkan-texture-view.md` | Vulkan の背後実装の view を作る操作（TASK-401）の所在と、引数を照らす順と返す値・写さない組 |
| `docs/vulkan-texture-copy-spec.md` | Vulkan の背後実装のコピーの指定の写し（TASK-403）の所在と、本リポの現状の事実・写しの関数と試験（1/4）・device の表を引く照らし（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4） |
| `docs/vulkan-texture-destroy.md` | Vulkan の背後実装のテクスチャの破棄（TASK-402）の所在と、本リポの現状の事実・テクスチャの破棄と device の要る試験（1/4）・受け付けない handle の破棄と識別子の再利用の device の要る試験（2/4）・描画先の破棄のロストの後の device の要る試験（3/4）・完了の条件の確かめ（4/4） |
| `docs/vulkan-shader-arith.md` | Vulkan の背後実装の f16・16bit storage・float の atomic の加算の有効化（TASK-942）の所在と、本リポの現状の事実・feature と有効にする機能の選び方（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3） |
| `docs/vulkan-dispatch-checked.md` | Vulkan の背後実装の `dispatch_checked` の宣言の照らしと `dispatch_ex` の呼び出しの数の試験（TASK-449）の所在と、本リポの現状の事実・`dispatch_ex` を数える包みと device に触る陽性対照の試験（1/4）・容量不足の束縛の C4 と上限を超える宣言の C8 の device の要る試験（2/4）・存在しない BufferHandle を束縛した M=0 の拒否と C5〜C8 のあふれの device の要る試験（3/4）・完了の条件の確かめ（4/4）・組を作る操作と使う操作の試験（補い 1/1） |
| `docs/vulkan-graphics-device.md` | Vulkan の背後実装の描画の device の要件（TASK-870）の所在と、本リポの現状の事実・要件を照らす関数の入力と返す値・差し込みの入口・試験・完了の条件の確かめ（4/4） |
| `docs/vulkan-apple-build.md` | macOS 向けのビルドに Vulkan の背後実装がどう含まれるかと、macOS 向けの lint の組（TASK-1514） |
| `docs/gl-adapter.md` | GL の背後実装の adapter の列挙（TASK-2596）・版の読み方（TASK-2603）・情報の読み方（TASK-2604）・sRGB のクリアの判定（TASK-2608）・debug の関数の選び方（TASK-2610）の所在と、模擬の部品で確かめた動き・完了の条件の確かめ（TASK-2596 の 4/4・TASK-2603 の 6/6・TASK-2604 の 6/6・TASK-2609 の 6/6） |
| `docs/gl-backend-skeleton.md` | GL の背後実装の骨格（TASK-2583）の feature・モジュール・target ごとの子と、型検査と `unsafe` の個数の試験の所在 |
| `docs/gl-device.md` | GL の背後実装の context の順番と、device を開く処理・片付け（TASK-2607）・sRGB のクリアのプログラム（TASK-2608）・名前を送るかの門（TASK-2610）・GL の関数の読み込み（TASK-2599）の所在と、模擬で確かめた動き・完了の条件の確かめ（TASK-2607 の 4/4・TASK-2610 の 4/4・TASK-2608 の 4/4） |
| `docs/gl-submit.md` | GL の背後実装の投入と完了の確かめ・待ち・使用中のバッファの解放（TASK-2694）の所在と、模擬で確かめた動き |
| `docs/gl-buffer-transfer.md` | GL の背後実装のバッファの 0 クリアとコピー（TASK-2680）の所在と、模擬で確かめた動き・完了の条件の確かめ |
| `docs/gl-egl-context.md` | GL の背後実装の EGL の context の作成（TASK-2599）の所在と、模擬で確かめた動き・完了の条件の確かめ |
| `docs/gl-egl-context-lifetime.md` | GL の背後実装の EGL の context の sRGB の有効化・debug のメッセージ・順番・破棄の、完了の条件の確かめ（TASK-2600） |
| `docs/gl-pipeline-input.md` | GL の背後実装が受けるパイプラインの入力の種類の照らし（TASK-2656）・計算のシェーダーの変換とコンパイル（TASK-2657）・計算のパイプラインを作る内側の関数（TASK-2664）の所在と動き・TASK-2656 と TASK-2657 の完了の条件の確かめ |
| `docs/gl-egl-setup.md` | GL の背後実装の EGL の display の用意（TASK-2598）の所在と動き・完了の条件の確かめ（TASK-2598 の 8/8） |
| `docs/gl-command-encoder.md` | GL の背後実装の記録先と命令の列（TASK-2686）の所在と、模擬で確かめた動き・完了の条件の確かめ |
| `docs/gl-fence.md` | GL の背後実装の fence（TASK-2692）と待ち（TASK-2693）の所在と、模擬で確かめた動き・完了の条件の確かめ |
| `docs/gl-texture-create.md` | GL の背後実装がテクスチャの記述子から target と確保の方式を選び、device の内側で確保して破棄する関数（TASK-2649・2650）の所在と、返す値・完了の条件の確かめ、GL の形式の対応表（TASK-2650） |
| `docs/gl-wgl-context.md` | GL の背後実装の WGL の context の作成（TASK-2601）の所在と、模擬で確かめた動き・完了の条件の確かめ |
| `docs/gl-query-set.md` | GL の背後実装の問合せの組の target の選び方・作成と破棄・命令の記録と実行・解決（TASK-2695・TASK-2696）の所在と、模擬で確かめた動き・完了の条件の確かめ |
| `docs/gl-simulation-completion.md` | GL の背後実装の模擬（TASK-2587）の完了の条件の確かめ |
| `docs/gl-transition.md` | GL の背後実装の用途の遷移と `glMemoryBarrier`（TASK-2685）の所在と、模擬で確かめた動き・完了の条件の確かめ |
| `docs/gl-sampler-create.md` | GL の背後実装のサンプラーの値の写し・作成と破棄（TASK-2653。完了の条件の確かめを含む）の所在と、模擬で確かめた動き |
| `docs/gl-bind-group.md` | GL の背後実装の束縛の組（TASK-2655）の所在と、模擬で確かめた動き |
| `docs/gl-binding-slots.md` | GL の背後実装の束縛の配置と slot の割り当て（TASK-2654）の所在と、返す値・完了の条件の確かめ |
| `docs/gl-texture-view.md` | GL の背後実装のテクスチャの view の作成と破棄（TASK-2652）の所在と、模擬で確かめた動き |
| `docs/gl-buffer-create.md` | GL の背後実装のバッファの確保の呼び方の選び・GL の呼び出し・確保と解放（TASK-2646）・CPU 側のメモリと読み戻し（TASK-2647）の所在と、模擬で確かめた動き・完了の条件の確かめ（TASK-2646 の 5/5・TASK-2647 の 6/6） |
| `docs/gl-buffer-map.md` | GL の背後実装のバッファの対応付けの所在・対応付けられるバッファ・照らす順・待ちと解除・ビュー・完了の条件の確かめ（TASK-2648） |
| `docs/session-record.example.json` | 回ごとの記録のダミーの記入例（値はすべてダミー） |
| `docs/run-record.example.json` | run ごとの記録のダミーの記入例（値はすべてダミー。書き出しの実物と一致） |
| `docs/validation-cost-line.example.json` | シェーダーの検証の有無の測定の結果の 1 行の見本（値はすべて作り物。TASK-1571） |
| `docs/validation-cost-device-names.example.txt` | 同じ測定で受ける device の名前と断る名前の例（書く側と読む側の試験が照らす。TASK-1571） |
| `docs/cuda-machine-code-recipe.example.json` | CUDA の機械語の記録を作る道具の作り方のファイルの見本（値はすべて作り物。TASK-2972） |
| `docs/cuda-machine-code-record.example.json` | 同じ道具の記録の見本（値はすべて作り物。TASK-2972） |
| `docs/repo-structure-details.md` | リポジトリ構造の詳細（`CLAUDE.md` の Repository Structure から移したツリーの詳細。原文のまま）と `docs/` の一覧の索引 |
| `docs/repo-structure/` | リポジトリ構造の詳細: `docs/` の一覧（`CLAUDE.md` の Repository Structure から移したツリーの行。原文のまま） |
| `docs/rules/` | `.claude/rules/contract-shaping-escalation.md` から移した細目（原文のまま） |
| `docs/spec/` | 仕様・フェーズ文書（private の submodule。前述の「仕様」） |
| `.gitmodules` | submodule 定義（`docs/spec` を `update = none` で登録） |
| `LICENSE-MIT`・`LICENSE-APACHE` | ライセンス（前述の「ライセンス」） |
| `.github/workflows/` | CI・AI PR レビュー・外部ソース自動追従・main の CI の赤の通知（後述の「CI」） |

## 必要なツール

| ツール | 用途 | 必須 |
|---|---|---|
| [GNU Make](https://www.gnu.org/software/make/) 3.81+ | `make` 入口 | ✓ |
| [rustup](https://rustup.rs/) | Rust ツールチェーン（`rust-toolchain.toml` に従い自動導入） | ✓ |
| [cargo-deny](https://github.com/EmbarkStudios/cargo-deny) 0.20.2 | 依存の監査（`make deny`。CI と同じ版を推奨） | 任意 |
| [jq](https://jqlang.org/) | 依存の版指定の検査（`make deps-check` / `make test-deps-check`） | 任意 |
| [Python](https://www.python.org/) 3.11 以上 | TOML 解析（`make deps-check` / `make test-deps-check`。標準ライブラリの `tomllib`。`make inventory-trace-check` / `make test-inventory-trace-check` / `make test-texture-format-key-check` / `make feature-key-check` / `make test-feature-key-check` も使う。`make test-session-record-check`・`make test-metal-session` / `make test-record-summary` / `make ci-frame-check` / `make test-ci-frame-check` / `make public-api-check` / `make test-public-api-check` / `make test-public-api-sdk-check` / `make dep-graph-wgpu-check` / `make test-dep-graph-wgpu-check` / `make baseline-positive-control` / `make test-baseline-positive-control` / `make upper-layer-check` / `make test-upper-layer-check` / `make upper-source-check` / `make test-upper-source-check` / `make deny` / `make public-name-check` / `make public-api-sdk-check` / `make test-public-api-diff` / `make test-publish-check` / `make test-rerun-compare` / `make test-spirv-repro-check` / `make wasm-size` / `make test-wasm-size` / `make wasm-verify` / `make wasm-node-check` / `make test-wasm-node-check` / `make wasm-web-load-check` / `make test-wasm-web-load-check` / `make wasm-build-check` / `make test-wasm-build-check` / `make wasm-backend-check` / `make test-wasm-backend-check` と `scripts/session-record-check.sh`・`scripts/metal-session.sh`・`scripts/public-api-diff.sh`・`scripts/publish-check.sh`・`scripts/rerun-compare.sh`・`scripts/core-deps-check.sh`・`scripts/test-core-deps-check.sh`・`scripts/exec-deps-check.sh`・`scripts/test-exec-deps-check.sh`・`scripts/exec-surface-check.sh`・`scripts/test-exec-surface-check.sh` は 3.8 以上で動く） | 任意 |
| [Python](https://www.python.org/) 3.8 以上 | `make verify` が試験の枠の記録から集計の表を作る（`scripts/record-summary.sh`。標準ライブラリだけ）。`make doctor` は無いとき・3.8 未満のときに失敗として知らせる | ✓ |
| [lefthook](https://lefthook.dev/) | Git hooks | ✓ |
| [editorconfig-checker](https://github.com/editorconfig-checker/editorconfig-checker) | `.editorconfig` 準拠チェック | ✓ |
| [ShellCheck](https://www.shellcheck.net/) | シェルスクリプトの lint | ✓ |
| [direnv](https://direnv.net/) | `.env` の自動読み込み | 任意 |

macOS（Homebrew）の例:

```bash
brew install lefthook editorconfig-checker shellcheck direnv rustup
rustup-init          # 初回のみ。以降は rust-toolchain.toml の版が自動で使われる
cargo install --locked cargo-deny@0.20.2   # 任意
```

`make doctor` で導入状況を確認できます（読み取りのみで、何も導入・変更しません）。

## セットアップ

```bash
make doctor   # 必要なツールが揃っているか確認する
make setup    # Git hooks を有効化し、.env が無ければ .env.example から作成する
direnv allow  # direnv を使う場合のみ。.envrc の読み込みを許可する
```

`make setup` は何度実行しても安全です（既存の `.env` は上書きしません）。

ビルド成果物（`target/`）は肥大化しやすいため、ルート `Cargo.toml` の `[profile.dev.package."*"]` で依存クレート
（workspace 外）のデバッグ情報を行番号のみにしています（`dev`・`test` に効き、本リポの crate は full debuginfo のままです。
`crates/contract` の macOS 向けの Metal の依存などの外部依存に効きます）。溜まった古い成果物は `cargo install cargo-sweep` のうえ
`cargo sweep --time 14`（14 日以上使われていない成果物を削除）で消せます。

## コマンド

| コマンド | 直接実行 | 内容 |
|---|---|---|
| `make help` | `scripts/help.sh` | 操作の一覧を表示する |
| `make doctor` | `scripts/doctor.sh` | 開発環境を診断する |
| `make setup` | `scripts/setup.sh` | Git hooks 有効化と `.env` 雛形の配置 |
| `make check` | `scripts/check.sh` | editorconfig-checker + shellcheck（ソースは変更しない） |
| `make verify` | `scripts/verify.sh` | `cargo fmt --check` + `cargo clippy`（`-D warnings`）+ `cargo test`（ソースは変更しない）。`cargo test` の 1 回だけ試験の枠の記録を新しい一時ディレクトリへ書かせ、試験の後に集計の表（機材の組み合わせ × ラベルの件数）を標準出力に出して一時ディレクトリを消す。呼び出し側の環境に `FANDHE_SILICON_TEST_RECORD_DIR` が既にあるときは上書きせず、集計も片づけもしない |
| `make darwin-clippy` | `scripts/darwin-clippy.sh` | macOS 向け（`aarch64-apple-darwin`）の clippy（`-D warnings`）を Linux でも流す型検査（workspace の `--all-features`、契約の crate の `backend-metal` だけの組、契約の crate の `backend-vulkan` を含む 3 組の計 5 回）。`rustup target add aarch64-apple-darwin` が要る（未導入は失敗）。ソースは変更しない。CI の `verify` ジョブも実行する |
| `make gl-target-check` | `scripts/gl-target-check.sh` | GL と DX12 の compute の背後実装のモジュールの型検査を Linux と Windows の 2 つの target で流し、期待する子だけがコンパイルされることを行ごとに出す。`x86_64-unknown-linux-gnu` と `x86_64-pc-windows-msvc` の target（`rustup target add`）が要る（未導入は失敗）。型検査だけでリンクしない。ソースは変更しない。CI の `verify` ジョブも実行する |
| `make test-gl-target-check` | `scripts/test-gl-target-check.sh` | `gl-target-check` 自体の回帰テスト（偽の cargo と、一時 workspace の実物の cargo・陽性対照）。`x86_64-unknown-linux-gnu` と `x86_64-pc-windows-msvc` の target が要る（未導入は失敗）。依存が取得済みならネットワーク不要。リポジトリのファイルは変更しない。CI の `verify` ジョブも実行する |
| `make gl-windows-clippy` | `scripts/gl-windows-clippy.sh` | Windows 向け（`x86_64-pc-windows-msvc`）の clippy（`-D warnings`）を、契約の crate の `backend-gl` だけの組、共通の crate の `ext-interop` だけの組、契約の crate の `backend-dx12-compute` を含む組の 3 組で Linux でも流す型検査。`rustup target add x86_64-pc-windows-msvc` が要る（未導入は失敗）。リンクしない。ソースは変更しない。CI の `verify` ジョブも実行する |
| `make test-gl-windows-clippy` | `scripts/test-gl-windows-clippy.sh` | `gl-windows-clippy` 自体の回帰テスト（偽の cargo・rustup と、一時 workspace の実物の cargo・陽性対照）。`x86_64-pc-windows-msvc` の target が要る（未導入は失敗）。ネットワーク不要。リポジトリのファイルは変更しない。CI の `verify` ジョブも実行する |
| `make build-profiles` | `scripts/build-profiles.sh` | contract crate の feature の組ごとに build / clippy / test、exec・upper の feature なしと `native-blocking-wait` 付きの clippy / test（exec は `fault-injection` 付きも）、wasm32 は check（contract・exec・upper。exec は `fault-injection` 付きも）と `crates/wasm-abi` の 2 版の release ビルド、core crate は feature なしで clippy / test（target は `rust-toolchain.toml` で導入。未導入なら失敗） |
| `make build-profiles-shard-1`・`make build-profiles-shard-2` | `scripts/build-profiles.sh --shard <n>` | `build-profiles` の分担。2 つを合わせると全部になる（CI の `build-profiles-1`・`build-profiles-2` ジョブと、macOS の `test-hooks-macos`〔分担 1〕・`verify-macos`〔分担 2〕ジョブが実行する） |
| `make build-profiles-shard-check` | `scripts/build-profiles-shard-check.sh` | 分担に漏れ・重複・空が無く `ci.yml` が ubuntu と macOS の両方で全部を呼ぶことの検査（偽の cargo。何もビルドしない。CI の `verify` ジョブも実行する） |
| `make test-build-profiles-shard-check` | `scripts/test-build-profiles-shard-check.sh` | 上の回帰テスト（合成の木と偽の cargo。CI の `verify` ジョブも実行する） |
| `make deny` | `scripts/deny.sh` | `cargo deny check`（advisories / bans / licenses / sources）+ workspace の path 依存が `crates/` の外を指さないことの検査 + `measure/`・`baseline-wgpu/`・`wasm/` の cargo-deny と `baseline-wgpu/`・`wasm/` の依存の承認の記録の検査 + 製品の依存グラフの wgpu 系 crate の検査 + 契約の crate のプロファイルごとの依存グラフの検査と陽性対照（jq・python3・git が要る） |
| `make deps-check` | `scripts/deps-check.sh` | 依存の版指定が `=x.y.z` の完全固定で、承認の記録（`deps-approved.toml`）と一致するかを検査（`cargo metadata` + `jq`。ソースは変更しない） |
| `make test-deps-check` | `scripts/test-deps-check.sh` | `deps-check` 自体の回帰テスト（一時 workspace の fixture で版指定・取得元・`[patch]`・承認の記録の各検査を検証。cargo + jq + python3。ネットワーク不要） |
| `make inventory-trace-check` | `scripts/inventory-trace-check.sh` | 一覧の各行の鍵が項目ファイルのどれかに現れるかを検査し（既定はファイル単位。項目の行への帰属は直接実行で `--item-rows` を付けたときだけ）、`--list` で対応の一覧を標準出力へ出す（手元だけ。`docs/spec` の取得が要り、無ければ終了コード 2。CI では実行しない。ソースは変更しない） |
| `make test-inventory-trace-check` | `scripts/test-inventory-trace-check.sh` | `inventory-trace-check` 自体の回帰テスト（合成 fixture で終了コード・標準出力・標準エラーの文言・違反の件数・鍵の秘匿・入力を変更しないことを検証。bash + python3。ネットワーク不要・`docs/spec` の取得は不要。CI の `test-hooks` ジョブも実行する） |
| `make test-texture-format-key-check` | `scripts/test-texture-format-key-check.sh` | `texture-format-key-check` 自体の回帰テスト（合成の入力で終了コード・出力・違反の件数・鍵の秘匿・入力を変更しないことを検証し、cargo があれば example の実物の出力の形も確かめる。bash + python3。ネットワーク不要・`docs/spec` の取得は不要。CI の `test-hooks` ジョブも実行する。検査本体は引数が要るため make ターゲットを持たない） |
| `make feature-key-check` | `scripts/feature-key-check.sh` | 機能の問合せの鍵の一覧（core の example の出力。`--keys` 省略時は cargo で実行する。スクリプトに `--example` を渡せば上限・downlevel の一覧も渡せる）を機能一覧の CSV の先頭の列に突き合わせ、過不足を検査する（手元だけ。`docs/spec` の取得が要り、無ければ終了コード 2。CI では実行しない。ソースは変更しない） |
| `make test-feature-key-check` | `scripts/test-feature-key-check.sh` | `feature-key-check` 自体の回帰テスト（合成の入力で終了コード・出力・違反の件数・鍵の秘匿・入力を変更しないことを検証し、cargo があれば example の実物の出力の形も確かめる。bash + python3。ネットワーク不要・`docs/spec` の取得は不要。CI の `test-hooks` ジョブも実行する） |
| `make ci-frame-check` | `scripts/ci-frame-check.sh` | `.github/workflows/ci.yml` が CI の枠の事実（集約ジョブの網羅・実行場所・失敗の握りつぶしが無いこと）を保っているかの検査（bash + python3。ソースは変更しない・ネットワーク不要。CI の `deny` ジョブも実行する） |
| `make test-ci-frame-check` | `scripts/test-ci-frame-check.sh` | `ci-frame-check` 自体の回帰テスト（合成 fixture。bash + python3。ネットワーク不要。CI の `deny` ジョブも実行する） |
| `make public-api-check` | `scripts/public-api-check.sh` | 4 crate の公開 API に wgpu 系の crate の型・経路が出ていないことの検査（rustdoc の JSON を数え、走査した公開アイテムの数を標準出力に出す。bash + python3 + cargo + git。専用の target ディレクトリに出力しソースは変更しない・ネットワーク不要。CI の `deny` ジョブも実行する） |
| `make measure-verify` | `scripts/measure-verify.sh` | 測定専用の別 workspace（`measure/`）の fmt --check / clippy（-D warnings）/ test / 依存の検査（cargo + jq + perl〔`POSIX` の module 付き〕。ソースは変更しない・ネットワーク不要。CI の deny-wasm ジョブも実行する） |
| `make baseline-verify` | `scripts/baseline-verify.sh` | 比較基準の別 workspace（`baseline-wgpu/`）の fmt --check / clippy（-D warnings）/ test（cargo。ソースは変更しない・ネットワーク不要。CI の deny ジョブも実行する） |
| `make wasm-verify` | `scripts/wasm-verify.sh` | wasm32 向けの別 workspace（`wasm/`）の fmt --check / clippy（ホストと wasm32、-D warnings）/ test / wasm32 の build / `crates/core`・`crates/exec`・`crates/upper`・`crates/contract` の試験の wasm32 型検査（exec は `fault-injection` 付きも、upper は `sync-request` だけ・`graphics` だけも）/ `crates/contract` の試験の wasm32 の simd128 の構成の clippy（-D warnings）/ wasm32 のコンパイル試験の検査（`scripts/wasm-compile-probe-check.sh` を呼ぶ）/ `crates/` の simd128 の cfg の検査（`scripts/wasm-build-check.sh --cfg-only` を呼ぶ）/ 依存の検査（cargo + jq。ソースは変更しない・初回は依存の取得が要る。CI の deny-wasm・wasm-arm64 ジョブも実行する） |
| `make wasm-size` | `scripts/wasm-size.sh` | wasm-bindgen の glue を含めた成果物の量（gzip 後）を、ビルド設定 4 つ × 出力先 2 つの 8 組で測って閾値と比べる（bash + python3 + cargo + wasm-bindgen の CLI 0.2.128。欠けた組は not-run で終了コード 1・前提の不足は 2。ネットワーク不要。CI は `wasm-arm64` ジョブが呼び、`deny`・`deny-wasm` ジョブは呼ばない）。`--require-exports` を付けて呼び、期待の export（7 名）が足りない組は not-run（missing-export）、数えない余分の項目がある組は not-run（unexpected-output）で終了コード 1。`scripts/wasm-size.sh --from-dir <dir>` なら生成済みの出力だけを測る |
| `make public-api-webgpu-check` | `scripts/public-api-webgpu-check.sh` | feature `native-blocking-wait` を外した構成で、契約のコア（`crates/core`・`crates/contract`）の公開面にブロッキング待ちの名前の公開アイテムが 0 件であること（内容の (1)）と、パイプライン生成の入力の形（`PipelineInput` の定義・`Wgsl` の variant・生成の関数の入力。内容の (2)）と、拡張 trait の feature `ext-interop` への閉じ込めと submit 系の `wait` 引数の形（内容の (3)）と、WebGPU の語を名前に含む公開の操作・型が無いこと（内容の (4)）の検査（TASK-241 のポインタ。(4) は TASK-155。あわせて `SubmitToken` を受ける公開の口を許可の一覧と照らす検査〔内容の (5)。TASK-313〕。語・名前は `public-api-webgpu-check.conf`。rustdoc の JSON は `public-api-check.sh --emit-json` で 3 回作る〔`--without-feature` で外す feature ごとに 2 回と、(5) 用に `--without-feature` なしの all-features で 1 回〕。bash + python3 + cargo + git。CI の deny ジョブも実行する） |
| `make public-name-check` | `scripts/public-name-check.sh` | 製品の crate の公開アイテムの名前に語の一覧（`public-name-check.conf`）の語が出ていないことの検査（rustdoc の JSON を数え、`--source` でソースの単語・呼び出しの形も数える。bash + python3 + cargo + git。専用の target ディレクトリに出力しソースは変更しない・ネットワーク不要。CI の deny ジョブも実行する） |
| `make public-api-sdk-check` | `scripts/public-api-sdk-check.sh` | 製品の 4 crate の公開 API と共通の crate の依存宣言にチップの SDK の crate が無いことの検査（rustdoc の JSON と cargo metadata を数える。`--json` / `--metadata-json` で一部だけの実行も可。JSON を作る段は `public-api-check.sh --emit-json` を共有。bash + python3 + cargo + git。専用の target ディレクトリに出力しソースは変更しない・ネットワーク不要。CI の deny ジョブも実行する） |
| `make test-public-api-check` | `scripts/test-public-api-check.sh` | `make public-api-check` の回帰テスト（合成 JSON と、実行時に作る一時 workspace の実物の rustdoc の JSON。bash + python3 + cargo + git。リポジトリのファイルは変更しない・ネットワーク不要。CI の `deny` ジョブも実行する） |
| `make test-public-api-sdk-check` | `scripts/test-public-api-sdk-check.sh` | `scripts/public-api-sdk-check.sh`（`make public-api-sdk-check`。公開 API と共通の crate の依存にチップの SDK の crate が無いことの検査）の回帰テスト（合成 JSON・合成 metadata・偽のコマンドと、実行時に作る一時 workspace の実物の rustdoc の JSON と cargo metadata。bash + python3 + cargo + git。リポジトリのファイルは変更しない・ネットワーク不要。CI の deny ジョブも実行する） |
| `make doctest-error-code-check` | `scripts/doctest-error-code-check.sh` | doctest の `compile_fail,E…` のエラーコードを `RUSTC_BOOTSTRAP=1` の `cargo test --doc` で照合する（bash + cargo。ネットワーク不要。CI の `deny` ジョブも実行する） |
| `make test-doctest-error-code-check` | `scripts/test-doctest-error-code-check.sh` | `make doctest-error-code-check` の回帰テスト（依存の無い一時 crate。bash + cargo。ネットワーク不要。リポジトリのファイルは変更しない。CI の `deny` ジョブも実行する） |
| `make core-deps-check` | `scripts/core-deps-check.sh` | 共通の crate（`crates/core`）が宣言する外部の crate の一覧が決められた一覧と完全に一致することと、その feature が契約の crate から転送されていることの検査（cargo metadata を読む。`--metadata-json` で差し替え可。bash + python3 + cargo + git。ソースは変更しない・ネットワーク不要。CI の deny ジョブも実行する） |
| `make test-core-deps-check` | `scripts/test-core-deps-check.sh` | `scripts/core-deps-check.sh` の回帰テスト（合成 metadata・偽のコマンド・実行時に作る一時 workspace の実物・公開 API の検査〔`make public-api-sdk-check`〕との突き合わせ。bash + python3 + cargo + git。リポジトリのファイルは変更しない・ネットワーク不要。CI の deny ジョブも実行する） |
| `make exec-deps-check` | `scripts/exec-deps-check.sh` | 下-2 の crate（`crates/exec`）の依存の向きの検査（依存の宣言・依存グラフ・ソースの crate 名。`--metadata-json` と `--tree-text` の組で差し替え可。終了コード 0 合格・1 違反・2 誤用または前提の不足。合格時は `ok:`、件数は `record:` の行。bash + python3 + cargo + git〔未導入は失敗〕。ソースは変更しない・ネットワーク不要。`make deny` には含めない・CI の deny ジョブも実行する） |
| `make test-exec-deps-check` | `scripts/test-exec-deps-check.sh` | `scripts/exec-deps-check.sh` の回帰テスト（合成の metadata・tree、偽のコマンドと、一時 workspace の実物の cargo metadata / cargo tree。向きの違う依存を 1 つ足すと落ちることを確かめる。bash + python3 + cargo + git・製品の依存が取得済みであること以外ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する） |
| `make exec-surface-check` | `scripts/exec-surface-check.sh` | 下-2 の crate（`crates/exec`）のソースの環境変数・ファイルの読み取りの字句と、既定の feature の公開の面にある試験用の口の名前と、操作を実行する関数の戻り値の型・一覧に無い公開の関数と、公開の引数・戻り値・欄に現れるシェーダー・成果物の型と引数の `str` の検査（`--crate-dir`・`--workspace-dir`・`--json-default`/`--json-all` で差し替え可。cargo を呼ぶ。終了コード 0 合格・1 違反・2 誤用または前提の不足。bash + python3 + cargo + git・ソースは変更しない・ネットワーク不要・CI の deny ジョブも実行する） |
| `make test-exec-surface-check` | `scripts/test-exec-surface-check.sh` | `scripts/exec-surface-check.sh` の回帰テスト（合成の入力と、実物の `crates/exec` を写した変異体と、実物の下-2 を写した一時 workspace の変異体。bash + python3 + cargo・ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する） |
| `make dep-graph-wgpu-check` | `scripts/dep-graph-wgpu-check.sh` | 製品の workspace の依存グラフの wgpu 系 crate を狭い定義と広い定義で数える検査。件数を標準出力の `record:` の行に出す（bash + python3 + cargo + git。ソースは変更しない・ネットワーク不要。`make deny` も呼ぶ） |
| `make baseline-positive-control` | `scripts/baseline-positive-control.sh` | 比較基準の別 workspace に依存グラフの検査と公開 API の検査を当てる陽性対照（狭い定義・広い定義・公開 API のそれぞれが 1 件以上で合格・どれか 0 件なら失敗。件数は `record:` の行。bash + python3 + cargo + git。`make deny` には含めず、CI の `deny` ジョブが `make deny` の後に呼ぶ） |
| `make test-baseline-positive-control` | `scripts/test-baseline-positive-control.sh` | `make baseline-positive-control` の回帰テスト（偽の検査で定義ごとの判定を、一時 workspace の実物の出力でも確かめる。python3 + cargo + git・ネットワーク不要。CI の `deny` ジョブも実行する） |
| `make profile-test-count-check` | `scripts/profile-test-count-check.sh` | 契約の crate の試験 `stub_device_profiles` を `build-profiles.sh` の 3 つのプロファイルの組に `test-support` を足した組で流し、通った本数と `graphics_` の試験の本数を期待と照らす検査（bash + cargo。ソースは変更しない・ネットワーク不要） |
| `make test-profile-test-count-check` | `scripts/test-profile-test-count-check.sh` | `make profile-test-count-check` の回帰テスト（合成の `build-profiles.sh` と偽の cargo。bash・ネットワーク不要） |
| `make upper-layer-check` | `scripts/upper-layer-check.sh` | 上の層（`crates/upper`）と測定の workspace に、unsafe の不在・チップの crate の不在・直接依存の許可リスト・測定のビルドで検証用の feature が有効でないことの 4 つの検査を当てる（件数は `record:` の行。bash + python3 + cargo + git・ネットワーク不要。`make deny` には含めず、CI の `deny` ジョブが呼ぶ） |
| `make test-upper-layer-check` | `scripts/test-upper-layer-check.sh` | `make upper-layer-check` の回帰テスト（合成の入力・偽のコマンド・一時 workspace の実物の cargo metadata・実物のリポジトリの合格。python3 + cargo + git・ネットワーク不要。CI の `deny` ジョブも実行する） |
| `make upper-source-check` | `scripts/upper-source-check.sh` | 上の層（`crates/upper`）のソースに、グローバルな状態と環境変数・ファイルの読み取りの字句の走査と、関数ごとの契約の呼び出しと失敗の構築の走査を当て、上の層と下-2（`crates/exec`）の `src/` で頭が `__backend_` の識別子が無いことを確かめる（`--queue-trait-file <path>` で契約の trait のファイルを差し替えられる。件数は `record:` の行。bash + python3・cargo 不要・ソースは変更しない・ネットワーク不要。`make deny` には含めず、CI の `deny` ジョブが呼ぶ） |
| `make test-upper-source-check` | `scripts/test-upper-source-check.sh` | `make upper-source-check` の回帰テスト（実物の `crates/upper`・`crates/exec` を写した変異体・陰性の対照・誤用（契約の呼び出しと失敗の構築を含む）・実物のリポジトリの合格。python3・ネットワーク不要。CI の `deny` ジョブも実行する） |
| `make publish-config-check` | `scripts/publish-config-check.sh` | 公開しない crate が publish の設定で公開できないこと・全 member の数え漏れ・公開する crate の依存の向きと取得元・名前が crates.io に未登録であることの検査（公開はしない。索引を読むためネットワークが要る。bash + python3 + cargo + git。CI の `deny` ジョブも呼ぶ） |
| `make test-publish-config-check` | `scripts/test-publish-config-check.sh` | publish-config-check の回帰テスト（合成の入力と偽の cargo / git。合格・違反の種類ごと・索引の「在る」「無い」「読めない」・公開の操作の引数。bash + python3。実物の cargo とネットワークは使わない。CI の `deny` ジョブも呼ぶ） |
| `make test-dep-graph-wgpu-check` | `scripts/test-dep-graph-wgpu-check.sh` | `scripts/dep-graph-wgpu-check.sh` の回帰テスト（合成 JSON・合成 tree と、実行時に作る一時 workspace の実物の cargo metadata / cargo tree。bash + python3 + cargo + git。リポジトリのファイルは変更しない・ネットワーク不要。CI の `deny` ジョブも実行する） |
| `make test-public-api-webgpu-check` | `scripts/test-public-api-webgpu-check.sh` | `make public-api-webgpu-check` の回帰テスト（ダミーの語の合成 JSON と、一時 workspace の実物の rustdoc の JSON。内容の (1)〜(5) を通す〔TASK-241・TASK-155・TASK-313〕。リポジトリを変更しない・ネットワーク不要。bash + python3 + cargo + git。CI の deny ジョブも実行する） |
| `make test-public-name-check` | `scripts/test-public-name-check.sh` | `make public-name-check` の回帰テスト（ダミーの語の合成 JSON・合成ソースと、実行時に作る一時 workspace の実物の rustdoc の JSON。bash + python3 + cargo + git。リポジトリのファイルは変更しない・ネットワーク不要。CI の deny ジョブも実行する） |
| `make test-public-api-diff` | `scripts/test-public-api-diff.sh` | `scripts/public-api-diff.sh`（同じ crate の 2 つの版の rustdoc の JSON から公開 API の差分を出す）の回帰テスト（合成 JSON だけ。bash + python3。cargo・ネットワーク不要。CI の `test-hooks` ジョブも実行する）。本体は比べる JSON のパスが要るため make ターゲットを持たず、`scripts/public-api-diff.sh <基準の JSON> <新しい版の JSON>` を直接実行する（終了コード 0 差分なし・1 差分あり・2 誤用または前提の不足） |
| `make test-publish-check` | `scripts/test-publish-check.sh` | `scripts/publish-check.sh`（crate を公開する前に流す照合）の回帰テスト（一時ディレクトリの合成の workspace と文書。bash + python3 + cargo + git。ネットワーク不要・`docs/spec` の取得は不要・リポジトリのファイルは変更しない。CI の `test-hooks` ジョブも実行する）。本体はサブコマンドと引数が要るため make ターゲットを持たず、直接実行する（`docs/publish-check.md`） |
| `make test-rerun-compare` | `scripts/test-rerun-compare.sh` | `scripts/rerun-compare.sh`（試験の枠の記録の部品の 2 つのディレクトリ、前の記録と新しい記録を比べる）の回帰テスト（合成の記録の部品だけ。bash + python3。cargo・ネットワーク不要。CI の `test-hooks` ジョブも実行する）。本体は比べる記録のパスが要るため make ターゲットを持たず、`scripts/rerun-compare.sh <前の記録のディレクトリ> <新しい記録のディレクトリ>` を直接実行する（終了コード 0 差分なし・1 差分あり・2 誤用・前提の不足・読めない記録） |
| `make test-spirv-repro-check` | `scripts/test-spirv-repro-check.sh` | `scripts/spirv-repro-check.sh`（GLSL を SPIR-V にコンパイルして出力の再現と検証器の報告の件数を見る）の回帰テスト（偽のコマンドと合成の入力だけ。bash + python3。cargo・ネットワーク不要。CI の `test-hooks` ジョブも実行する）。本体は GLSL の引数が要るため make ターゲットを持たず、`scripts/spirv-repro-check.sh [--glslang <コマンド>] [--spirv-val <コマンド>] <名前>=<GLSL のパス>...` を直接実行する（終了コード 0 再現かつ報告なし・1 不一致または報告あり・2 誤用・前提の不足・コンパイルの失敗） |
| `make test-wasm-size` | `scripts/test-wasm-size.sh` | `make wasm-size` の回帰テスト（合成の入力と偽の cargo / wasm-bindgen だけ。bash + python3。CLI・ネットワーク不要。リポジトリのファイルは変更しない。CI の `deny-wasm` ジョブも実行する） |
| `make wasm-build-check` | `scripts/wasm-build-check.sh` | wasm32 の cdylib の 2 版の成果物の判別・公開の型の存在・simd128 の `cfg` を行ごとに match / mismatch / not-run で出す（bash + python3 + cargo + wasm32 の target。`Makefile` の入口は共通の crate の型の名前を `--require-type` で渡す。CI の `deny-wasm` ジョブも実行する。`--cfg-only` の `cfg:` の行は `make wasm-verify` の中でも流れる） |
| `make wasm-backend-check` | `scripts/wasm-backend-check.sh` | 背後実装の feature を付けた wasm32 の cargo check・Vulkan・CUDA・GL のモジュールの除外と Metal のモジュールが空であること・wasm32 の依存グラフのチップの SDK の件数を行ごとに出す（bash + python3 + cargo + wasm32 の target。CI の `deny-wasm` ジョブも実行する） |
| `make test-wasm-backend-check` | `scripts/test-wasm-backend-check.sh` | `make wasm-backend-check` の回帰テスト（合成の rustdoc JSON・tree と偽の cargo、一時 workspace の実物の検査と陽性対照。ネットワーク不要。リポジトリのファイルは変更しない。CI の `deny-wasm` ジョブも実行する） |
| `make wasm-compile-probe-check` | `scripts/wasm-compile-probe-check.sh` | wasm32 の組（`build-profiles.sh` の注記の行の組）で一時の crate を `cargo check` し、呼べない呼び出しが期待のエラーコードで落ち、呼べる呼び出しと feature を足した陽性対照が通ることを行ごとに出す（bash + cargo + wasm32 の target。`make wasm-verify` の中でも流れる〔CI の deny-wasm・wasm-arm64 ジョブ〕） |
| `make test-wasm-compile-probe-check` | `scripts/test-wasm-compile-probe-check.sh` | `make wasm-compile-probe-check` の回帰テスト（合成の `build-profiles.sh` と偽の cargo。CI の `deny-wasm` ジョブも実行する） |
| `make test-wasm-build-check` | `scripts/test-wasm-build-check.sh` | `make wasm-build-check` の回帰テスト（合成の入力・偽の cargo と一時 workspace のダミーの crate。ネットワーク不要。リポジトリのファイルは変更しない。CI の `deny-wasm` ジョブも実行する） |
| `make wasm-node-check` | `scripts/wasm-node-check.sh` | wasm32 の .wasm を wasm-bindgen の glue 越しに Node で呼び、結果を参照と照合して行ごとに match / mismatch / not-run を出す土台（bash + python3 + Node v24.13.0 + wasm-bindgen の CLI が要る実物の実行。`--wasm-simd128 <path>` で simd128 の `.wasm` も渡せる。`--output-dir <dir>` で native-scalar の生成の行の保存の形を書き出し、`--recount <dir>` で保存の形だけから件数を数え直す（python3 だけ）。`--record-dir` と `--record-combination` を組で渡したときだけ行の結果を記録の部品へ書く。終了コード 0 全行一致・1 不一致か未実施・2 前提の不足か不正。CI は `wasm-arm64` ジョブが呼ぶ） |
| `make test-wasm-node-check` | `scripts/test-wasm-node-check.sh` | `make wasm-node-check` の回帰テスト（偽の node・wasm-bindgen・cargo と合成の結果。bash + python3 + node。ネットワーク不要。CI の `test-hooks` ジョブも実行する） |
| `make wasm-web-load-check` | `scripts/wasm-web-load-check.sh` | wasm-bindgen の `--target web` の出力を Node で読み込み、4 組 × 11 項目の行を出す検査（Node v24.13.0 と wasm-bindgen の CLI が要る実物の実行。CI の `wasm-arm64` ジョブが呼ぶ） |
| `make test-wasm-web-load-check` | `scripts/test-wasm-web-load-check.sh` | `make wasm-web-load-check` の回帰テスト（偽の node・cargo・wasm-bindgen と、本物の node で偽の glue を読む。ネットワーク不要。リポジトリのファイルは変更しない。CI の `deny-wasm` ジョブも実行する） |
| `make wasm-bundler-load-check` | `scripts/wasm-bundler-load-check.sh` | wasm-bindgen の `--target bundler` の出力を Rspack で束ねて Node で読み込み、4 組 × 11 項目の行を出す検査（Node v24.13.0 と wasm-bindgen の CLI と `wasm/node/bundler` の `npm ci --ignore-scripts` が要る実物の実行。CI の `wasm-arm64` ジョブが呼ぶ） |
| `make test-wasm-bundler-load-check` | `scripts/test-wasm-bundler-load-check.sh` | `make wasm-bundler-load-check` の回帰テスト（偽の node・cargo・wasm-bindgen と、本物の node で偽の glue を読む。ネットワーク不要。リポジトリのファイルは変更しない。CI の `deny-wasm` ジョブも実行する） |
| `make test-session-record-check` | `scripts/test-session-record-check.sh` | `session-record-check` 自体の回帰テスト（合成 fixture。bash + python3。ネットワーク不要）。検査本体は引数が要るため make ターゲットを持たず、`scripts/session-record-check.sh <path>` を直接実行する（`--input-fd <番号>` は `perf-record-check.sh --session` が 1 回だけ読んだバイト列を渡すための連携用の口。手で使うものではない） |
| `make test-perf-record-check` | `scripts/test-perf-record-check.sh` | `perf-record-check` 自体の回帰テスト（合成 fixture。bash + python3。cargo・ネットワーク不要）。検査本体は引数が要るため make ターゲットを持たず、`scripts/perf-record-check.sh <path>` または `--session <回の記録> [--clock <CPU の時計の 1 行>...] [<path>...]` を直接実行する（`--clock` は回のディレクトリの `clock/` の直下の 1 行を渡す。置き場と権限の条件は [docs/metal-run-procedure.md](docs/metal-run-procedure.md)） |
| （make ターゲットなし）`scripts/spirv-repro-check.sh [--glslang <コマンド>] [--spirv-val <コマンド>] <名前>=<GLSL のパス>...` | `scripts/spirv-repro-check.sh` | GLSL の compute シェーダーを入力ごとに別の一時ディレクトリで 2 回 SPIR-V にコンパイルし、出力の SHA-256 が一致するかを見る。1 回目の出力は `spirv-val` にも通し、報告の件数を入力ごとに数える。`glslangValidator`（`--glslang` で差し替え可）・`spirv-val`（`--spirv-val` で差し替え可）と python3 が要る。例: `scripts/spirv-repro-check.sh add=/path/add.comp`。終了コード: 0 全件一致かつ報告 0 件 / 1 不一致または報告のある入力あり / 2 誤用・前提の不足・コンパイルの失敗・spirv-val を実行できない |
| `make test-record-summary` | `scripts/test-record-summary.sh` | `record-summary` と `verify.sh` の記録の扱いの回帰テスト（合成の部品と偽の cargo。bash + python3。ネットワーク不要）。集計の本体は引数（部品のディレクトリ）が要るため make ターゲットを持たず、`scripts/record-summary.sh <dir>` を直接実行する。CI の `test-hooks` ジョブが実行し、`test-hooks-macos` ジョブでは標準の bash 3.2 でも直接実行する |
| `make test-metal-session` | `scripts/test-metal-session.sh` | `metal-session` 自体の回帰テスト（macOS のコマンドは偽のコマンドで差し替えるので Linux でも流れる。bash + python3 + git。ネットワーク不要）。本体はサブコマンド（`probe` / `run` / `redact` / `scan`）と引数が要るため make ターゲットを持たず、`scripts/metal-session.sh` を直接実行する。CI の `deny` ジョブと `test-hooks`・`test-hooks-macos` ジョブも実行する |
| `make test-hooks` | `scripts/hooks/test-hooks.sh` | フックスクリプト自体の回帰テスト（一時 git リポジトリで検出・許可ケースを検証。bash + git のみ） |

整形は `cargo fmt --all` で行います（`make verify` は差分の検出のみ）。

## Git hooks

`make setup` 後、以下が自動実行されます。

- **pre-commit**
  - 簡易シークレット検知（`.env` 系ファイルの追加、トークン形式・秘密鍵・認証情報入り URL・ハードコード値）。
    保守的なヒューリスティックであり、網羅的なスキャナの代替ではありません
  - staged ファイルの editorconfig-checker
  - staged の `*.sh` に対する shellcheck
  - staged の `*.rs` に対する `rustfmt --check`
- **commit-msg**: [Conventional Commits](https://www.conventionalcommits.org/ja/) 形式の検証
  （`<type>[(<scope>)][!]: <要約>`、type は `feat` `fix` `docs` `style` `refactor` `perf` `test` `build` `ci` `chore` `revert`）

hooks に引っかかった場合は原因を修正してから再コミットしてください。`--no-verify` によるバイパスは行いません。

開発速度を落とさないため、hooks には staged ファイル限定で一瞬で終わる検査と、コミット単位でしか意味がない検査
（シークレット検知・コミットメッセージ）だけを置きます。clippy・test・cargo-deny など重い処理や CI と重複する検査は
CI（`.github/workflows/ci.yml`）で行います。手元で CI 相当を確認する場合は `make check` / `make verify` / `make deny` / `make deps-check` / `make test-deps-check` / `make test-inventory-trace-check` / `make test-texture-format-key-check` / `make test-feature-key-check` / `make test-session-record-check` / `make test-perf-record-check` / `make test-metal-session` / `make test-record-summary` / `make ci-frame-check` / `make test-ci-frame-check` を実行してください。
時間予算（pre-commit 合計 1 秒未満）と判断手順は `.claude/rules/git-hooks.md` に定義しています。

フックスクリプト（`scripts/hooks/*.sh`）自体のテストもフックには置かず、CI の `test-hooks` ジョブ（`make test-hooks`）で
Linux について実行し、macOS（標準の bash 3.2 を含む）は `main` への push でだけ実行します（PR では macOS を走らせません）。`scripts/hooks/` を変更したらローカルでも `make test-hooks` を実行してください。

## CI

| ワークフロー | 内容 |
|---|---|
| `ci.yml` | `check`: ローカル・hooks と同じ `make check` を実行する（editorconfig-checker / shellcheck はバージョン固定 + SHA256 検証で導入）。`verify` / `deny`: ローカルと同じ `make verify` / `make deny` を実行する（`verify` は試験の枠の記録から集計の表をジョブのログに出し〔記録のファイルは残さず、artifact にも PR の Summary にも出さない〕、続けて `make build-profiles-shard-check` / `make test-build-profiles-shard-check` / `make profile-test-count-check` / `make test-profile-test-count-check` を、`deny` は続けて `make baseline-positive-control` / `make upper-layer-check` / `make upper-source-check` / `make deps-check` / `make test-deps-check` / `make test-perf-record-check` / `make ci-frame-check` / `make test-ci-frame-check` / `make public-api-check` / `make test-public-api-check` / `make test-dep-graph-wgpu-check` / `make test-baseline-positive-control` / `make test-upper-layer-check` / `make test-upper-source-check` / `make public-name-check` / `make test-public-name-check` / `make public-api-sdk-check` / `make test-public-api-sdk-check` / `make core-deps-check` / `make test-core-deps-check` / `make exec-deps-check` / `make test-exec-deps-check` / `make exec-surface-check` / `make test-exec-surface-check` / `make doctest-error-code-check` / `make test-doctest-error-code-check` / `make public-api-webgpu-check` / `make test-public-api-webgpu-check` を実行する。jq・python3 は runner 同梱。toolchain は `rust-toolchain.toml`、cargo-deny はバージョン固定 + SHA256 検証で導入）。`build-profiles-1`・`build-profiles-2`: `make build-profiles-shard-1` / `make build-profiles-shard-2`（`make build-profiles` の分担）。`deny-wasm`: `make measure-verify` / `make wasm-verify` / `make wasm-build-check` / `make test-wasm-web-load-check` / `make test-wasm-bundler-load-check` / `make test-wasm-size` / `make test-wasm-build-check` / `make wasm-backend-check` / `make test-wasm-backend-check` / `make test-wasm-compile-probe-check`（所要を縮めるため `deny` から分けた）。`wasm-arm64`: Linux arm64（GitHub ホステッドの ubuntu-24.04-arm）で `make wasm-verify` / `make wasm-size` / `make wasm-node-check` / `make wasm-web-load-check` / `make wasm-bundler-load-check` を実行する（Node と wasm-bindgen の CLI はバージョン固定 + SHA256 検証で導入。キャッシュなし）。`pr-title`: PR タイトルを commit-msg フックと同じスクリプトで検証する（squash merge でコミット件名になるため）。`test-hooks`（ubuntu-latest）・`test-hooks-macos`（macos-latest）: フックスクリプト自体の回帰テスト（どちらも `make test-hooks`。あわせて `make test-session-record-check` / `make test-metal-session` も流し、`test-hooks` は `deny` から移した依存の取得に頼らない回帰テスト `make test-inventory-trace-check` / `make test-texture-format-key-check` / `make test-feature-key-check` / `make test-record-summary` / `make test-wasm-node-check` / `make test-public-api-diff` / `make test-rerun-compare` / `make test-spirv-repro-check` と、公開の前に流す照合の回帰テスト `make test-publish-check` も流す〔toolchain は `rust-toolchain.toml`〕。`test-hooks-macos` では標準の bash 3.2 でも直接実行する。`test-hooks-macos` ではあわせて `scripts/test-record-summary.sh` も標準の bash 3.2 で直接実行し、最後に `make build-profiles-shard-1` を流す）。`ci-complete`: 全ジョブ結果の集約。`main` 向けの PR の変更が検査の読まないパス（`.agents/**`・`.claude/**`〔`.claude/hooks/**`・`.claude/settings*.json` を除く〕・`skills-lock.json`・`CLAUDE.md`・`AGENTS.md`・`docs/**/*.md`・`docs/spec`）だけなら、`test-hooks`・`verify`・`build-profiles-1`・`build-profiles-2`・`deny`・`deny-wasm`・`wasm-arm64` の重い step を Fandhe-AI/actions の changed-paths の判定で省き、`test-hooks-macos`・`verify-macos` は PR ではジョブごと起動せず main への push でだけ起動する（2026-12-08 の利用者の決定。`ci-complete` は pull_request のときだけ、この 2 ジョブの skipped を許容する）（step を省いたジョブは success で終わり check 名は変わらない。依存の監査などは省かない。main への push は常に全体実行。詳細は `.claude/rules/github-actions.md` の「発火条件」） |
| `ai-review.yml` | Fandhe-AI/actions の ai-review（codex・antigravity ほか）による PR 自動レビュー。集約ジョブ `ai-review / ai-review-gate` が codex・antigravity の成功と、local LLM が完走して出した P0/P1 の有無を束ねる |
| `update-external.yml` | エージェントスキル（`skills-lock.json`）と submodule（`.gitmodules`）の日次自動追従 PR。secrets は org の `SUBMODULE_PAT` を使う（`SKILLS_PAT` 未登録時は共通側が `SUBMODULE_PAT` へフォールバック）。作成する PR には `dependencies` / `automated` ラベルが付く |
| `main-red-notify.yml` | main への push の `ci.yml`（`CI`）の最新の run が success 以外で終わったら Issue を起票し、success に戻ったら close する（Fandhe-AI/actions の main-red-issue。`workflow_run` で起動し、checkout も secrets も使わない。PR の HEAD に check を出さないため、必須チェックにも `ci-complete` の `needs` にも入れない） |

- `main` には ruleset `main-protection` を適用している（`setup-repo-guards` スキルの手順で導入）
  - 削除・force push の禁止、PR 必須（承認数 0・レビュースレッドの resolve 必須・squash merge のみ）
  - required status checks（`strict` は無効。どれも GitHub Actions の発行に束縛）:
    `ci-complete`・`ai-review / ai-review-gate` と、
    `ci.yml` の個別ジョブ（`check` / `verify` / `deny` / `test-hooks`〔check 名 `hook script tests (ubuntu-latest)`〕/ `test-hooks-macos`〔check 名 `hook script tests (macos-latest)`〕/ `pr-title` / `wasm-arm64`〔check 名 `wasm32 build + size + node (ubuntu-24.04-arm)`〕）の check 名。
    分割で足した `build-profiles-1`・`build-profiles-2`・`deny-wasm`（check 名 `make build-profiles (shard 1/2)`・`make build-profiles (shard 2/2)`・`make wasm-verify + measure-verify`）も必須に足す（分割の PR のマージの直後に登録する。登録までは `ci-complete` が失敗を止める）。
    個別ジョブも登録するのは、implement-issue-tree の自動マージ前ゲートが PR 上の全 check を必須チェックに含めることを要求するため
    （`ci-complete` の集約は従来どおり維持する）。ai-review の必須は gate 1 本だけで、provider ごとのチェックは必須に入れない（理由と autoMerge の `coveredChecks` は `.claude/rules/github-actions.md`）。ai-review のレビュー基準は `AGENTS.md`
- マージ設定は squash のみ（コミット件名 = PR タイトル、本文 = PR 本文）・マージ後のブランチ自動削除
- CI にジョブを追加したら `ci-complete` の `needs` にも必ず追加する

## MCP サーバー

`.mcp.json` はベースとして空（`"mcpServers": {}`）にしてある。派生リポジトリで必要なサーバーを追加する。
API キー等は値を直接書かず `"${EXAMPLE_API_KEY:-}"` のように環境変数参照とし、実値は `.env`（direnv 経由）に置く。

## 環境変数

- 雛形は `.env.example`（キー名と空値・ダミー値のみ）、実値は `.env`（git 管理外）に置きます
- direnv を導入している場合、`.envrc` が `.env` をシェルへ読み込みます
- 個人用の追加設定は `.envrc.local`（git 管理外）に置けます

## 派生リポジトリでの拡張

1. **言語固有のコマンド**: `scripts/` に処理（例: `scripts/verify.sh`）を追加し、`Makefile` に 1 行で呼ぶターゲットと `## ` コメントを足し、`scripts/help.sh` の一覧も更新する（中身の無いターゲット `@true` 等は置かない）
2. **`make check` の拡張**: `scripts/check.sh` に fmt チェック・lint 等を追記する（自動修正は別ターゲットに分ける）
3. **hooks の追加**: `.claude/rules/git-hooks.md` の時間予算と判断手順に従う。staged 限定で 1 秒未満の検査のみ `lefthook.yml` に job を追加し（実体が長くなる場合は `scripts/hooks/` へ切り出す）、テスト・ビルド等は `ci.yml` にジョブを追加して `ci-complete` の `needs` にも加える
4. **EditorConfig**: 言語ごとのセクション（例: `[*.rs] indent_size = 4`）を `.editorconfig` に追加する
5. **`.gitignore`**: ビルド成果物（`/target`・`/dist`・`node_modules/` 等）を追加する
