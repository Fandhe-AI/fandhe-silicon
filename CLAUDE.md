# CLAUDE.md

## Overview

fandhe-silicon は、fandhe-ai・vector-db・fandhe-3d で共用する独立した低レイヤーの CPU／GPU 基盤
（device・メモリ・実行・同期・能力問合せ・診断）の実装リポジトリ。Metal・Vulkan・CUDA を背後実装とし、
wgpu を依存関係から外せる状態を目指す。

- 開発基盤は [Fandhe-AI/template-dev](https://github.com/Fandhe-AI/template-dev) 由来（Makefile → `scripts/`・lefthook・CI）
- 実装言語は Rust（edition 2024・stable）。workspace は spec D-33 の 3 段 + 共通 crate に対応する 4 crate + wasm32 向けの cdylib `wasm-abi` の骨格（外部依存は `crates/contract` の macOS 向けの Metal の依存と、wasm32 以外の CUDA の依存 `cudarc` と Vulkan の依存 `ash` だけ・全 crate `publish = false`。`core` は条件なしで共通の型の module（`hash`・`execution`・`capability`・`texture_format`・`texture_format_features` など。一覧は構成ツリーの `core/` の行）を公開し、`test-support`・`fault-injection`・`graphics`・`artifact-inspection`・`wgsl` の裏に試験・故障の差し込み・描画・成果物の検査の口・WGSL のソースの解析の module を持つ）
- 本リポは **public**、仕様・フェーズ文書は **private** の `Fandhe-AI/fandhe-silicon-spec`（`docs/spec` submodule。`update = none`）
- ライセンスは MIT OR Apache-2.0

## Repository Structure

```text
fandhe-silicon/
├── CLAUDE.md
├── README.md
├── Cargo.toml                # workspace（edition・lints を一元管理）
├── Cargo.lock
├── rust-toolchain.toml       # stable + rustfmt / clippy
├── public-name-check.conf    # public-name-check の語の一覧（`--config` で渡す）
├── public-api-webgpu-check.conf  # public-api-webgpu-check の語の一覧と、関数の名前の節 `[submit-token-ops]`（`--config` で渡す）
├── deny.toml                 # cargo-deny（ライセンス・ソース・wgpu 系の禁止。baseline-wgpu/deny.toml は禁止を外した別 workspace 用）
├── deps-approved.toml        # 依存の承認の記録（deps-check が検査。今は 6 件）
├── Makefile                  # scripts/ を呼ぶだけの薄い入口（make help）（編集方針: .claude/rules/makefile.md）
├── lefthook.yml              # pre-commit / commit-msg（方針: .claude/rules/git-hooks.md）
├── skills-lock.json          # エージェントスキルの取得元・ハッシュ（update-external で日次追従）
├── .agents/skills/           # スキル実体（外部取得物）
├── .claude/
│   ├── agents/               # research / implement / testing / quality / docs
│   ├── rules/                # 委譲・コーディング・セキュリティ・spec 機密等の規約
│   ├── skills/               # .agents/skills/ への symlink
│   ├── workflows/
│   │   └── implement-issue-tree.js  # → ../skills/implement-issue-tree/scripts/ への symlink
│   └── settings.json         # SessionStart / PostToolUse hooks
├── measure/                  # 測定専用の別 workspace（TASK-6・TASK-27）。共有 crate `measure-perf`（`measure/crates/perf/`: 標本・run ごとの統計・run 間の集計・run ごとの記録の書き出し・性能値を採る前の門の規則・PoC ごとの変動の幅の規則・記録済みの行からラベルを再現して期待と突き合わせる `replay`・`metal-session.sh probe` の JSON から環境の断面を作る `probe`・記録を読んで run 間の集計を出すコマンド `across-runs` と記録のパスを受ける再現のコマンド `variation-replay`）・CPU の演算の時間を腕ごとに測って記録を書く crate `measure-cpu-ops-arm`（`measure/crates/cpu-ops-arm/`: bin `cpu-ops-arm`。契約の crate の `cpu-ops` と core の `test-support` に path で依存し、`DefaultCpuOps` の scalar 版・simd 版の 10 腕を測る。aarch64 の neon が有効なビルドでは simd の腕の出力の sha256 を既知の値と照合する。腕ごとの測定の直前・直後に `--probe-script` のスクリプトを起動して環境の断面を作る〔TASK-2962〕）・時刻の分解能を測る crate `measure-clock-resolution`（`measure/crates/clock-resolution/`: CPU の時計の分解能を測って 1 行の JSON を出す bin `clock-resolution` と、GPU の時計の分解能を測って run ごとの記録を書く bin `gpu-resolution`〔`src/bin/gpu-resolution/` の中の module だけで、lib の公開面には出さない。macOS だけで測る。測定の直前と直後に引数のパスの `metal-session.sh probe` を起動する。確かめたビルドの印（`build.rs` が埋める `CLOCK_RESOLUTION_PINNED_BUILD`。ビルド元の commit の SHA）が無い、または `--repo-commit` と一致しないビルドでは記録を作らず、印はビルドのときに環境変数で付ける〕。`measure-perf`・`measure-metal-gemm-arm`・core に path で依存する。TASK-2950）・検出の結果を数える crate `measure-detect`（`measure/crates/detect/`: 変異体ごとの分類・検出率の下限・上限とセルのラベル・件数を引数で受けて下限・上限を出すコマンド `detect-bounds`・無害な変異体ごとの分類・偽陽性率の下限・上限とラベル・経路ごとの合算と全経路で未達の読み・成功基準の集約と 1 行の JSON の書式・件数を引数で受けて集約を 1 行の JSON で出すコマンド `detect-aggregate`・子プロセスを起動して終了・signal・打ち切りを区別して返し出力を上限つきで取り込む supervise（Unix のみ）・`cargo test` の出力から試験ごとの結果と signal の番号を読む testout・基準と変異体の run から陽性・陰性・完走しない・型で拒否を返す d1（Unix のみ）・作業ツリーで cargo のビルドと試験を流して判定の入力を作る run_tree と、型で拒否を作り直しの対象とする is_rebuild_target（Unix のみ）・基準と変異体の作業ツリーを引数で受けて判定を 1 行の JSON で出すコマンド detect-d1（Unix のみ）・検出手段の一覧表の型と 1 行の JSON の書式 `means_table`・測定ごとの台帳 `Ledger` と経路ごとに当てた列の読み出し・一覧表を期待と照らす `check_expectations` と、一覧表を引数で受けて照らし 1 行の JSON で出すコマンド `detect-means-table`・変異体の一覧の型と JSON の書き出し・読み込み `manifest`・一覧の SHA-256 と凍結の記録の書き出し・読み込み・照らし `freeze`〔`crates/core` に path で依存する〕・2 つの一覧の差を種類別に出す `manifest_diff`・一覧の件数と内訳・無害な要素の審査の記録・`observations` の ID を期待と照らす `manifest_check`・一覧と凍結の記録のファイルを引数で受けて検査・凍結の記録の書き出し・照らし・差を出すコマンド `detect-manifest`・審査の確認の記録の型と JSON の書き出し・読み込み `review_record`・一覧と審査の確認の記録を突き合わせて違反を出す `review_check`・一覧と審査の確認の記録のファイルを引数で受けて違反を出すコマンド `detect-review`・順序の記録の型と JSON の書き出し・読み込み `order_record`・順序の記録と一覧と凍結の記録を照らして違反を返す `order_check`・作業の場の記録・規則の型と JSON の書き出し・読み込みと、見てはいけない物の混入の違反を返す `view_check`・順序の記録と一覧と凍結の記録のファイル、作業の場の記録と規則のファイルを引数で受けて違反を出すコマンド `detect-order`・順序の逆転・混入・凍結の後の作り直しの見本の試験と `detect-order` の境界の入力の試験）・Metal 直接の GEMM の腕の crate `measure-metal-gemm-arm`（`measure/crates/metal-gemm-arm/`: core に path で依存し、固定の rev のカーネルのソースを取得して sha256 で照らす bin `fetch-kernel-source` を持ち、macOS 向けに Metal を直接呼んで GEMM の門の 1 セルを投入する腕も持つ〔`objc2` 系 3 件に依存。`unsafe` は `src/metal.rs` だけ（ほかに `unsafe fn` の `run_g5` を呼ぶ `#[ignore]` 付きの device の試験 `tests/gate_g5.rs`）。門の 1 セルを device で流す試験は `#[ignore]` 付き。cooperative matrix の GEMM の MSL と起動の形は `src/coopmat.rs`〔TASK-1009〕。MSL から作った metallib で `G7` のセルを投入する `run_g7` と、その橋の `src/metallib.rs` も持つ。実行時に照らすソースで 1 セルを投入する腕も持つ。固定のソースの f32 の加算を要素数 1 で投入して投入ごとの CPU の時間と GPU の時間を返す safe な `run_single_element_add_gpu_times` と、その device の要らない検査 `src/single_add.rs` も持つ〔TASK-2950〕〕）・実行時に受けるカーネルの一覧の検査と受け付けの crate `measure-kernel-accept`（`measure/crates/kernel-accept/`: 一覧のファイルの形の検査 `manifest`・MSL の入口名の抜き出し `scan`・一覧の 1 行から空の配置のパイプラインを作る bin `accept-kernel`。core の `test-support` と `measure-metal-gemm-arm` に path で、macOS 向けに契約の crate の `backend-metal` に path で依存する。`unsafe` を書かない。受け付けの device の試験は `#[ignore]` 付き〔TASK-485〕）・上の層を通す経路と下-1 を直接呼ぶ経路に同じ dispatch の入力を流して記録の時点の結果を比べる crate `measure-upper-dispatch`（`measure/crates/upper-dispatch/`: core の `test-support`・上の層・契約の crate〔macOS は `backend-metal`、feature `cuda` で `backend-cuda`〕に path で依存する。`unsafe` を書かない。試験用の device で流す試験は `tests/stub_device.rs`〔TASK-2403〕、Metal の device の要る試験は `tests/metal_dispatch.rs`〔TASK-2403〕。配置と定数から CUDA の `CudaC` のカーネルを組み立てる `src/cuda.rs` と、その device に触らない試験 `tests/cuda_kernel.rs`〔TASK-2425〕、CUDA の device の要る試験 `tests/cuda_dispatch.rs`〔TASK-2425〕）。製品の workspace の外（ルート `exclude`）。検査は `make measure-verify`（CI の `deny` ジョブも呼ぶ）
├── wasm/                     # wasm32 向けの別 workspace（TASK-22）。member `wasm/crates/glue`（package `wasm-glue`・cdylib）が `crates/contract` に path で依存し、試験用に `crates/core` にも path で依存する。member `wasm/crates/parity-host`（package `wasm-parity-host`・bin。入力と参照をファイルに書く host 側の道具）が `crates/contract` と `crates/core` に path で依存する（向きは wasm/ → 製品だけ）。製品の workspace の外（ルート `exclude`）。wasm-bindgen は wasm32 向けにだけ宣言。検査は `make wasm-verify`（CI の `deny` ジョブも呼ぶ）。`wasm/node/` は Node での照合の土台の入力（`cases.json`・`cases-reference-unavailable.json`）とスクリプト（`run-glue.cjs`・`load-web.mjs`。Cargo の member ではない）。`wasm/node/bundler/` は bundler の出力を束ねて読む検査の npm の置き場と観測・束ねのスクリプト（`package.json`・`package-lock.json`・`observe.mjs`・`entry.mjs`・`build.mjs`）
├── baseline-wgpu/            # 比較基準の wgpu を置く別 workspace（基盤の依存グラフの外。`make deny` が cargo-deny〔`baseline-wgpu/deny.toml`〕と deps-check をかけ、`make baseline-verify` が fmt / clippy / test を流す〔CI の `deny` ジョブ〕。wgpu は `=30.0.1` で固定、アダプタ列挙の smoke bin と公開 API に wgpu の型を出す lib crate、cooperative matrix の WGSL の腕の lib crate `crates/gemm-arm`〔`crates/core` へ path で依存。device の経路と門の run の bin を持つ〕、MPS の腕の lib crate `crates/mps`〔`crates/core` へ path で依存。macOS 向けの `run_matmul` と、macOS 向けだけの objc2 系 3 件の依存を持つ〕・実行時に照らす WGSL の経路・Metal で直接流す経路（TASK-1010））
├── crates/
│   ├── core/                 # fandhe-silicon-core: 3 段で受け渡す共通型（外部依存なし。条件なしの `texture_format`〔テクスチャの形式の型と性質の関数〕・`complex`〔複素数の値の型 4 精度・並び・ホストのバイト列との変換〕・`texture_format_key`〔形式の問合せの鍵の一覧と行の表〕・`texture_format_features`〔形式ごとの能力の値の型と組み立ての口と読み出し〕・`feature_key`〔機能の問合せの鍵の定数と一覧・表示先の鍵 `FEATURE_SURFACE`〕・`capability_table`〔能力の表の行の型と鍵で引く関数〕・`compile_diagnostic`〔コンパイルの診断の型と行・列から offset を求める関数〕・`capability_requirement`〔能力の要求の型・要求を引く表の行・宣言とまとめる関数・段階の比較・能力の問合せに当てる関数〕・`limit_key`・`downlevel_key`〔上限と downlevel の問合せの鍵の定数と一覧〕・`value_key`〔値を指す鍵の型と上限の値の鍵の定数と一覧〕・`texture`〔テクスチャの次元・大きさ・用途・記述子・handle の型と handle の問い合わせ・作成の記述子の検査・操作の時点の用途と view の形式の検査・storage texture のアクセスの型・storage texture の束縛の用途とシェーダーとの照合の検査・テクスチャを作る操作の trait `TextureOps`・コピーの転送元・転送先の指定の型・view の型と元のテクスチャの問い合わせ・テクスチャと view の破棄の操作・サンプラーを作る操作〕・`sampler`〔サンプラーの記述子の値の型・記述子・handle・比較関数の型〕・`spirv`〔SPIR-V のバイト列から語の列を作る型と関数と、`const` の文脈で作るマクロ `spirv_words_const!`〕・`render_target`〔描画先の handle の型と、device の識別子の照合の関数〕・`memory`〔`BufferUsage`・`BufferHandle`・`MemoryOps`〔`download_blocking` は feature `native-blocking-wait` の裏〕・バッファの引数検査の純粋関数・部分範囲の型 `BufferSlice` と作る口・入れ子の絞り・範囲と全体を束縛の値へ写す口・書き込み用のビューの型 `MappedRangeMut` と長さ・空の判定・ビューの範囲の絞り・記録先へのバッファのコピーとクリアの記録〕。条件なしの `binding`〔束縛の宣言・束縛の組・配置・パイプラインの配置の型〕・`hash`〔SHA-256〕・`error`〔エラー・完了状態・理由の型〕・`capability`〔能力問合せの型・上限の表 `LimitsTable`・形式ごとの能力の値を返す操作 `texture_format_features`・テクスチャとサンプラーを作る操作の行の鍵・鍵の一覧の識別 `KeyList` と一覧の問合せ `query_list`〕・`device`〔device の要求・所有形態の型・device の口の trait `Device`/`DeviceProvider` と診断の型 `DeviceDiagnostics`・テクスチャを作る操作の口 `textures()`・成果物の検査の口 `artifact_hooks()`〔feature `artifact-inspection` の裏〕・明示の破棄の口 `destroy`〕・`execution` の compute の型〔`PipelineHandle`・`Binding`・`ConstantBinding`・`ThreadgroupMemory`・`BindingLayout`・`CommandQueue` の `dispatch_checked`（既定の本体）・`max_buffer_bytes`（必須）・`ComputeOps`〕と間接実行の引数の型〔`DrawIndirectArgs`・`DrawIndexedIndirectArgs`・`DispatchIndirectArgs`〕とパイプライン統計のフラグの組と問合せの結果の大きさ・位置・問合せの組の個数と解決先の検査〔`PipelineStatisticsFlags`・`QUERY_SIZE`・`QUERY_SET_MAX_QUERIES`・`QUERY_RESOLVE_BUFFER_ALIGNMENT`・`validate_query_set_count`・`validate_query_resolve`〕と引数の宣言の検査の純粋関数〔C4〜C8 の `validate_dispatch_operands`・C1・C3 の `validate_declared_operands`・続けて呼ぶ `validate_operands`〕・`validation`〔検証レイヤーの不正の受け口〕・`error_scope`〔範囲の種類の型と捕捉されなかったエラーの口と保持の部品・範囲の開始と終了の trait と guard・呼んだスレッドごとの積み・故障の差し込みの見本への配線と検証の報告の配送の順〕・`artifact_cache`〔成果物キャッシュのエントリの型・読み込み時の照合・台帳〕・`query_set`〔問合せの組の型・問合せの組を作る操作の trait `QuerySetOps`・確かめた解決先の台帳 `ResolveLedger`〕。`test-support` の裏に `capability_rule`・`capability_table_check`・`texture_format_query_check`・`parity`・`test_frame`・`rerun`・`stub_device`・`dispatch_inputs`・`route_evidence`〔経路の突き合わせの値の型と 1 回の呼び出しの照合・呼び出しの数え上げと試験の枠への受け渡し〕・`ptx_search`〔PTX のテキストを関数ごとに分けて命令の opcode にパターンを当てて数える純粋関数と結果を 1 行ずつ出す例 `ptx_search_lines`〕・`air_search`〔Metal の中間表現のテキストを関数ごとに分けて命令の名前を数える純粋関数と、入口の組ごとに N・G の件数を判定する関数〕、`fault-injection` の裏に `fault`、`artifact-inspection` の裏に `artifact`〔成果物の検査の口の trait `ArtifactHooks`〕、`wgsl` の裏に `wgsl`〔WGSL のソースの字句・構文の解析と、構文の誤りの位置つきの診断・`ArtifactRejected` への写し〕、`graphics` の裏に `graphics`〔描画の公開の型と `GraphicsOps`・描画先の大きさとバイト数の純粋関数・描画先からバッファへの写しの書き込み先の検査・描画先の破棄の操作・表示先の設定の大きさの検査・表示先から取得した結果の型・描画パスの状態の値の型と範囲つきの描画の範囲の型と検査・描画パスの状態を設定する操作・mesh shader の描画の操作・デバッグ用のマーカーとグループの操作と名前の検査〕）
│   ├── contract/             # fandhe-silicon-contract: 下-1（backend-metal / vulkan / cuda feature。backend-dx12-compute は中身のない仮の置き場で既定では無効。`cpu-ops` の裏に `cpu_ops`〔CPU の演算の trait・型と scalar 版・wasm32 の simd128 版・aarch64 の NEON 版・部分 Top-k の 2 メソッドと番兵〕。feature `artifact-inspection`・`wgsl` は core の同名 feature へ転送する）
│   ├── exec/                 # fandhe-silicon-exec: 下-2（共通操作・代わりの実行。公開の型〔`OptIn`・`Route`・`OpId`・`UnavailableReason`・`RouteReport`・`Outcome`・`F32DenormalReport`・`F32DenormalBehavior`・`F32DenormalBasis`・`F16FmaOperands`・`SubgroupSumU32Operands`・`SubgroupSumF32Operands`・`AtomicAddOperands`〕、下-2 の値 `Exec`〔`new`・`deny_by_default`・`default_opt_in`〕と入口を呼ぶ前に経路の報告を返す `query_route` と 7 つの入口〔`f16_fma`・`subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add`・`external_interop_shared_memory`・`hardware_ray_tracing`・`unified_memory_sharing`〕。試験用の feature `fault-injection`〔core の同名 feature へ転送・既定では無効〕の下に `Exec::force_unsupported` と `UnavailableReason::ForcedUnsupported`、`Exec::inject_denormal`・`DenormalInjection`・`F32DenormalBasis::Injected`。4 つの入口は最初に要素数と出力の数を検査〔`length`〕。4 つの入口は経路 `Route::Cpu` で host で計算〔`cpu`〕し、device の形では buffer を読み出して計算し書き戻す〔`device_cpu`。feature `native-blocking-wait` の下〕。f32 の非正規化数を判定して (操作, 経路) ごとに保持〔`denormal`〕）
│   ├── upper/                # fandhe-silicon-upper: 上（wgpu 風の層。forbid(unsafe_code)。公開の型: device・queue・記録先・投入前の値・投入の印・compute のパス・compute のパイプライン・束縛の組・バッファ）
│   └── wasm-abi/             # fandhe-silicon-wasm-abi: wasm32 向けの cdylib（依存は contract だけ。forbid(unsafe_code)。`docs/wasm32-build.md`）
├── .github/workflows/        # ci.yml / ai-review.yml / update-external.yml / main-red-notify.yml
├── docs/contract/            # 契約の明文のまとめと、形を決める作業の手順書（書式・更新の順は README）
├── docs/workspace-boundary.md  # 製品 workspace の境界の案内（決定の記録の正は private spec）・今の値の補い（base 5ea11ff）
├── docs/wgpu-baseline-record.md  # 比較基準の wgpu の版の記録の書式（理由・経緯は private spec）
├── docs/baseline-wgpu.md     # 比較基準の wgpu の置き場の所在・製品 workspace を守る仕組み・別 workspace の配置・版の記録・確かめ方・CI での検査（1/4）・腕の crate（2/4）・今の値の補い（base d082bc1）・今の値の補い（base 5fa953d）（TASK-7・TASK-1010）
├── docs/baseline-gemm-arm.md  # 比較基準の別 workspace の cooperative matrix の GEMM の腕の crate の所在・本リポの現状の事実・WGSL と詰め物（2/4）・device の経路と門の run の bin（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base d082bc1）（TASK-1010）
├── docs/baseline-source-gemm-arm.md  # 比較基準の別 workspace の、実行時に照らす WGSL と Metal で直接流す GEMM の経路の所在・本リポの現状の事実・実行時に照らす WGSL の読み込みと起動の形（5/11）・2 つの device の経路（6/11）・門の run の device の試験（7/11）・pipeline の作成の間の記録の受け取り（8/11）・受け取ったテキストの言語版と束縛の番号の読み取り（9/11）・受け取ったテキストを Metal で直接流す経路（10/11）・門の run の device の試験（11/11）・完了の条件の確かめ（11/11）（TASK-1010）
├── docs/baseline-mps-arm.md  # 比較基準の MPS の腕の所在と、本リポの現状の事実・セルの計画と入力の詰め替え（1/3）・MPS の呼び出しと device の要る試験（2/3）・完了の条件の確かめ（3/3）（TASK-1011）
├── docs/baseline-passthrough-pipeline.md  # 比較基準の別 workspace の、passthrough と hal で pipeline を作る腕の所在と、本リポの現状の事実・passthrough と hal の pipeline の作成の橋（2/4）・pipeline の作成の device の要る試験（3/4）・完了の条件の確かめ（4/4）（TASK-1012）
├── docs/upper-layer-check.md  # 上の層の検査の所在・出力の読み方・振る舞いと対応するテスト・確かめ方（TASK-15）
├── docs/upper-compute-path.md  # 上の層の device・queue・記録先・投入の印の型の所在・型ごとの動き・feature・確かめ方（TASK-2386）・device・queue・記録先・投入の印の型（1/5）・compute のパスの開始と終了（2/5）・バッファの包み（3/5）・試験用の device での試験（4/5）・完了の条件の確かめ（5/5）・パイプライン・束縛の組・dispatch（6/7）・完了の条件の確かめ（7/7）・今の値の補い（base 2f36d3d）・今の値の補い（base c956c96）
├── docs/upper-source-check.md  # 上の層のソースの走査の所在と、本リポの現状の事実・環境変数・ファイルの読み取りとグローバルな状態の走査（1/4）・関数ごとの契約の呼び出しと失敗の構築の走査（2/4）・CI への組み込み（3/4）・完了の条件の確かめ（4/4）・`dispatch_workgroups` の行・同じ名前の定義が複数ある関数の行（5/5）・段の表・今の値の補い（base f4b9d8f）（TASK-2387）
├── docs/upper-layer-crate-check.md  # 上の層の crate の実物に当てた検査の記録の所在と、本リポの現状・unsafe と直接依存の記録（1/3）・単独のビルドと feature の木の記録（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 6a62700）・今の値の補い（base 2f36d3d）・今の値の補い（base c956c96）・今の値の補い（base f4b9d8f）・今の値の補い（base 1b5ab17）・今の値の補い（base 55fd9c1）・今の値の補い（TASK-2386 の 7/7）（TASK-262）
├── docs/cross-layer-types.md  # 層をまたぐ型の受け渡しの試験の所在・層をまたぐ受け渡しの試験（1/2）・完了の条件の確かめ（2/2）・段の表・今の値の補い（base 2f36d3d）・今の値の補い（base c956c96）・下-2 の計算の補い（TASK-260）
├── docs/upper-exec-same-device.md  # 上の層と下-2 を 1 つの device で通す試験の所在・上の層と下-2 を 1 つの device で通す試験（1/3）・上の層の検査を新しい試験を含む構成に当てた記録（2/3）・完了の条件の確かめ（3/3）・段の表・今の値の補い（base c956c96）・今の値の補い（base f4b9d8f）・今の値の補い（base 904126a）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 1b5ab17）・今の値の補い（base 55fd9c1）・今の値の補い（TASK-2386 の 7/7）（TASK-261）・CPU の経路の試験の補い（TASK-260）
├── docs/upper-dispatch-check.md  # 上の層と下-1 の直接を比べる試験の所在・比べ方・device に触らない試験・device の要る試験・確かめ方・完了の条件の確かめ（4/4）（TASK-2403）・CUDA の `CudaC` のカーネルの組み立て（1/5）・CUDA の device の要る試験（2/5）・完了の条件の確かめ（5/5）（TASK-2425）・段の表
├── docs/baseline-positive-control.md  # 比較基準への陽性対照の所在・出力の読み方・振る舞いと対応するテスト・確かめ方（TASK-12）
├── docs/sha256-hash.md       # SHA-256 の関数の所在・振る舞い・対応するテスト・確かめ方（TASK-471）
├── docs/decision-table.md    # 決定表の純関数と型の所在・公開名・対応するテスト・確かめ方（TASK-141・TASK-143）
├── docs/decision-policy-mocks.md  # 決定表の出力を受ける 2 つの利用コードの模擬（TASK-219）の所在と、本リポの現状の事実・利用コードの模擬と device に触らない試験（1/3）・Metal の request の失敗と能力の問合せの結果を利用コードの模擬へ流す試験（2/3）・完了の条件の確かめ（3/3）
├── docs/artifact-input-types.md  # 成果物の受け付けに使う公開の型の所在・現状の型・対応するテスト・確かめ方・完了の条件の確かめ（6/6）（TASK-470）
├── docs/spirv-words.md       # SPIR-V のバイト列から語の列を作る操作の所在と、本リポの現状の事実・現状の形（2/5）・現状の形（3/5）・試験（4/5）・完了の条件の確かめ（5/5）（TASK-1682）
├── docs/contract-error-types.md  # 契約のエラー・完了状態の型の所在と、本リポの現状の事実・現状の形（2/8〜7/8）・完了の条件の確かめ（8/8）・今の値の補い（base 3e32680）・今の値の補い（base 1dcd7241）（TASK-269）
├── docs/contract-device-types.md  # 契約の公開の型の所在と、本リポの現状の事実・現状の形（2/6〜4/6）・確かめ（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base 25d8dc2）・背後実装をまたぐ device の識別子の源・今の値の補い（base 3e32680）・`Device::artifact_hooks`・今の値の補い（base 31705608）（TASK-136）
├── docs/contract-backend-set.md  # 背後実装の集合とビルドが持つ背後実装の問合せの所在と、本リポの現状の事実（TASK-139）・完了の条件の確かめ（8/8）
├── docs/instance-flags.md    # 背後実装の指定の対応の試験の所在と、背後実装の指定の対応の試験（1/6）・確かめ方・段の表・instance の旗の型（2/6）・STRICT を立てたときの機能 ID の絞り（3/6）（TASK-1390）
├── docs/contract-device-stub-check.md  # スタブの実装の契約テストの所在と、本リポの現状の事実・形の設計（2/6）・実装（3/6）・テスト（4/6）・CI への組み込み（5/6）・確かめ（6/6）・契約テストの実装（7/8）・完了の条件の確かめ（8/8）・compute の口の契約テスト（9/9）・描画の口の契約テスト（10/10）・成果物の検査の口の契約テスト（11/11）・今の値の補い（base 6b35dd9）・今の値の補い（base 3e32680）・今の値の補い（base 371a82d）・今の値の補い（base eda0509）・今の値の補い（base 3cd4a0c）・今の値の補い（base dfe9a2c）（TASK-137）
├── docs/stub-device.md       # 試験用の device の所在と、本リポの現状の事実・現状の形（2/5）・試験（3/5）・公開 API の検査（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 6b35dd9）・今の値の補い（base 25d8dc2）・今の値の補い（base 2f36d3d）（TASK-156）・今の値の補い（base 70ab958）・今の値の補い（base 2b3b38b）・今の値の補い（base 3cd4a0c）
├── docs/contract-memory-types.md  # バッファ・メモリ操作の公開の型の所在と、本リポの現状の事実・現状の形（2/6）・試験（3/6）・試験（4/6）・試験（5/6）・完了の条件の確かめ（6/6）（TASK-308）・コールバックの `Send` 要求の型検査・今の値の補い（base 25d8dc2）・今の値の補い（base 3e32680）（TASK-240）
├── docs/contract-binding-types.md  # 束縛の宣言・束縛の組・配置・パイプラインの配置の公開の型の所在と、本リポの現状の事実・対応するテスト・確かめ方（TASK-419）
├── docs/contract-compute-types.md  # compute の dispatch に渡す公開の型と簡易版 dispatch の既定の本体の所在と、本リポの現状の事実・対応するテスト・確かめ方・今の値の補い（base dd1a116）（TASK-769）・今の値の補い（base 70ab958）・今の値の補い（base 2847d3c）・今の値の補い（base c9eef53）
├── docs/compile-diagnostics.md  # コンパイルの診断の型と診断の一覧を返す操作の口の所在・型・操作の口と既定の本体・確かめ方（TASK-504）・Metal の説明文からの診断と上書き（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・CUDA の NVRTC のログの解析（TASK-541 の 1/4）・CUDA の `compile_diagnostics` の上書き（TASK-541 の 2/4）・CUDA の device の要る試験（TASK-541 の 3/4）・完了の条件の確かめ（TASK-541 の 4/4）
├── docs/wgsl-syntax.md      # WGSL のソースの解析の所在と、本リポの現状の事実（TASK-1617）・feature と位置の型（2/12）・字句解析（3/12）・宣言・属性・指示（4/12）・型と式（5/12）・文・診断・入口（6/12）・字句解析の入力ごとの試験（7/12）・宣言・属性・指示の受理の試験（8/12）・型・式・文の受理の試験（9/12）・構文の誤りの試験（10/12）・契約の crate の feature 越しの試験（11/12）・完了の条件の確かめ（12/12）・段の表
├── docs/compute-encoder-lifetime-check.md  # compute の記録先の借用の寿命と定数の渡し方の試験の所在と、本リポの現状の事実・記録先の型と借用の試験（1/3）・定数を dispatch ごとに渡す形の試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 2f36d3d）（TASK-772）
├── docs/device-compute.md   # device から compute の口へ届く読み出しの所在と、本リポの現状の事実・現状の形（1/3）・Metal の上書き（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 6b35dd9）・今の値の補い（base d533488）・今の値の補い（base dd1a116）（TASK-2956）・今の値の補い（base 70ab958）・今の値の補い（base 2847d3c）・今の値の補い（base 36d319c8）
├── docs/device-textures.md  # device からテクスチャを作る操作へ届く口の所在と、本リポの現状の事実・現状の形（1/4）・試験用の device の答え（2/4）・到達の試験（3/4）・完了の条件の確かめ（4/4）・段の表・サンプラーを作る操作・今の値の補い（base 6b35dd9）・作る操作の行の能力の問合せ（1/2）・作る操作の行の鍵の完了の条件の確かめ（2/2）（TASK-150）・今の値の補い（base 70ab958）
├── docs/render-target-handle.md  # 描画先の handle の型（`RenderTargetHandle`）と照合の関数（`check_render_target_device`）の所在と、本リポの現状の事実・現状の形（1/4・2/4）・試験（3/4）・完了の条件の確かめ（4/4）・描画の操作越しの確かめ（5/5）・今の値の補い（base 6b35dd9）（TASK-375）
├── docs/graphics-types.md    # 描画の公開の型と操作の trait の所在・現状の形（1/4）・device の口と試験用の device（2/4）・CI への組み込み（3/4）・型の試験（4/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い・描画パスの状態の操作の型の試験の補い・今の値の補い（base 2f36d3d）・今の値の補い（base 78c172a）（TASK-837）
├── docs/render-pass-types.md  # 描画パスの状態の値の型と範囲つきの描画の範囲の型と検査の所在と、記録の所在・描画パスの状態の値の型と範囲の型と検査（1/4）・描画パスの状態を設定する操作と試験用の device の返し（2/4）・外の crate からの試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 2f36d3d）（TASK-838）
├── docs/draw-ops-types.md   # mesh shader の描画の操作と試験用の device の返しの所在と、記録の所在・mesh shader の描画の操作と試験用の device の返し（1/3）・外の crate からの試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 2f36d3d）・今の値の補い（base 801a89d）（TASK-839）
├── docs/render-debug-types.md  # 描画パスのデバッグ用のマーカーとグループの操作の所在・名前の検査・開いたグループの数え・試験用の device の返し・問合せの添字の照らしと遮蔽の offset の計算・外の crate からの試験（TASK-840）
├── docs/render-query-ops.md  # 描画パスの問合せの組の種類と添字の照らしと記録先の数えの所在・種類と添字の照らし・記録先の数え・試験・タイムスタンプの書き込みとパイプライン統計の開始の操作・外の crate からの試験（7/8）・完了の条件の確かめ（8/8）（TASK-840）
├── docs/graphics-signature-check.md  # 描画の操作の引数と戻りの型を固定する試験の所在と、本リポの現状の事実・署名の型の試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 2f36d3d）（TASK-908）
├── docs/offscreen-target-check.md  # 描画先の大きさとバイト数の純粋関数の所在・振る舞い・対応するテスト・確かめ方・入力の検査（2/4）・境界の入力の試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 2f36d3d）（TASK-374）
├── docs/offscreen-limit-rejection.md  # 描画先の大きさの上限超過を拒む検査と試験の対応の所在・検査の順と比べる値・試験の対応・確かめ方・完了の条件の確かめ（2/2）（TASK-1247）
├── docs/copy-target-check.md  # 描画先からバッファへの写しの書き込み先の検査の所在・振る舞い・対応するテスト・確かめ方・境界の入力の全組の試験（2/2）・完了の条件の確かめ（2/2）・今の値の補い（base 2f36d3d）（TASK-591）
├── docs/surface-types.md     # 表示先の設定の大きさの検査と取得の結果の型の所在と、記録の所在・設定の大きさの検査（1/4）・取得の結果の型（2/4）・境界の入力と対応の試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 2f36d3d）・今の値の補い（base 801a89d）（TASK-654）
├── docs/surface-mode-types.md  # 表示モードの型と一覧の作り方・解決の所在と、記録の所在・表示モードの型と関数（1/6）・合成の方式の型と関数（2/6）・色空間の型と関数（3/6）・表示モードと合成の方式の全組の試験（4/6）・色空間の全組の試験（5/6）・公開 API の検査と完了の条件の確かめ（6/6）（TASK-2320）
├── docs/contract-submit-types.md  # 投入まわりの公開の型と `CommandQueue` の所在と、本リポの現状の事実・対応するテスト・確かめ方（TASK-588）
├── docs/contract-interop-types.md  # 相互運用の公開の型と `ExternalInterop` の所在と、本リポの現状の事実・対応するテスト・確かめ方（TASK-717）
├── docs/interop-rejection-counting.md  # 同一 GPU の拒否の後の共有の操作の計数の所在と、本リポの現状の事実・試験（1/3）・試験（2/3）・確かめ方・完了の条件の確かめ（3/3）（TASK-753）
├── docs/interop-flow-check.md  # 外部メモリと完了の合図を別の device へ渡して描く 4 段の試験の所在と、本リポの現状の事実・所在・4 段の試験（1/4）・例外 API の走査（2/4）・確かめ方・完了の条件の確かめ（4/4）（TASK-991）
├── docs/contract-buffer-query.md  # バッファの大きさ・用途の問合せの所在と、本リポの現状の事実・現状の形（2/6・3/6）・試験（4/6）・方針の整理（5/6）・完了の条件の確かめ（6/6）（TASK-310）
├── docs/contract-fault-injection.md  # 故障の差し込みの部品の所在と、本リポの現状の事実・現状の形（2/8〜6/8）・試験（7/8）・使い分けの手順（8/8）・完了の条件の確かめ（8/8）（TASK-271）・完了不明の投入を再試行しないことの試験（TASK-274）・能力の問合せの値の差し替え（TASK-921 の 1/6）・今の値の補い（base 48025c6）・今の値の補い（base 3e32680）・今の値の補い（base 1c25605）・今の値の補い（base 075fb6da）・今の値の補い（base 3ae802a0）・今の値の補い（base 1dcd7241）
├── docs/validation-intake.md  # 検証レイヤーの不正の受け口と失敗の種類の入口の所在と、本リポの現状の事実・現状の形・段の表・確かめ方（TASK-554）
├── docs/device-lost-notify.md  # ロストの通知先の関数の型を native と wasm32 で確かめる試験の所在と、本リポの現状の事実・確かめ方（TASK-138）
├── docs/error-scope.md       # 捕捉されなかったエラーの口とエラーの範囲の所在と、本リポの現状の事実（TASK-140）・捕捉されなかったエラーの口と保持（1/5）・範囲の開始と終了（2/5）・故障の差し込みの見本への配線と配送の順（3/5）・共通の crate と契約の crate の項目ごとの試験（4/5）・完了の条件の確かめ（5/5）
├── docs/failure-class-contract-test.md  # 失敗の種類を戻り値だけで区別する共通の契約テストの所在と、本リポの現状の事実・値の出どころ・対応する試験・段の表・確かめ方（TASK-272）
├── docs/contract-limits-table.md  # 能力の問合せの上限の表の所在と、本リポの現状の事実・現状の形・対応するテスト・確かめ方・完了の条件の確かめ・今の値の補い（base 48025c6）（TASK-157）
├── docs/capability-query-rules.md  # 能力の問合せの共通の規則の所在と、本リポの現状の事実・現状の形（2/6〜5/6）・完了の条件の確かめ（6/6）・今の値の補い（base 48025c6）・今の値の補い（base 3e32680）・今の値の補い（base 1417dc5）・今の値の補い（base 1dcd7241）（TASK-273）
├── docs/texture-format-types.md  # テクスチャの形式の型の所在と、本リポの現状の事実・現状の形（2/6）・CI への組み込み（3/6）・試験（4/6）・試験（5/6）・完了の条件の確かめ（6/6）・既存の 2 型からの変換（7/8）・完了の条件の確かめ（8/8）・今の値の補い（base 2f36d3d）（TASK-1312）
├── docs/texture-types.md     # テクスチャの値・記述子・handle の型の所在と、本リポの現状の事実・現状の形（1/6・2/6・3/6）・試験（4/6）・CI への組み込み（5/6）・完了の条件の確かめ（6/6）（TASK-371）
├── docs/texture-descriptor-check.md  # テクスチャの作成の記述子の検査の所在と、本リポの現状の事実・現状の振る舞い（1/6）・形式と次元の組・mip の段数（2/6）・一時的な描画先・マルチサンプル・view_formats（3/6）・操作の時点の用途と view の形式（4/6）・対応するテスト・項目ごとの受理と拒否の入力の試験（5/6）・確かめ方・完了の条件の確かめ（6/6）・段の表（TASK-1942）
├── docs/storage-texture-access.md  # storage texture のアクセスの型と束縛の検査の所在・アクセスの型（1/4）・束縛の用途とシェーダーとの照合（2/4）・項目ごとの受理と拒否の入力の試験（3/4）・完了の条件の確かめ（4/4）（TASK-1944）
├── docs/texture-view-destroy-copy.md  # テクスチャのコピーの指定の型・view の型・描画先の破棄の操作・テクスチャと view の破棄の操作の所在・コピーの転送元・転送先の指定の型（1/5）・view の型と元のテクスチャの問い合わせ（2/5）・描画先の破棄の操作と試験用の device の描画先の表（3/5）・項目ごとの共通の試験（4/5）・完了の条件の確かめ（5/5）・テクスチャと view の破棄の操作・今の値の補い（base 6b35dd9）（TASK-372）
├── docs/sampler-types.md     # サンプラーの記述子の型の所在・値の型（1/4）・記述子と handle（2/4）・外の crate からの試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 6b35dd9）・比較関数の型と記述子の比較関数の欄（5/7）・比較関数の外の crate からの試験（6/7）・完了の条件の確かめ（7/7）（TASK-373）・今の値の補い（base 70ab958）
├── docs/texture-format-keys.md  # テクスチャの形式の問合せの鍵の一覧と行の表の所在と、本リポの現状の事実・現状の形（1/4）・書き出しと一覧との突き合わせの検査（2/4）・CI への組み込み（3/4）・完了の条件の確かめ（4/4）（TASK-1313）
├── docs/feature-keys.md      # 機能の問合せの鍵の一覧と能力の表の枠の所在と、本リポの現状の事実・現状の形（1/6）・能力の表の行の型と引き方（2/6）・表の網羅の検査の道具と差分の台帳（3/6）・鍵の一覧と表の枠の試験（4/6）・機能一覧との突き合わせの検査と CI への組み込み（5/6）・完了の条件の確かめ（6/6）（TASK-1114）
├── docs/limit-downlevel-keys.md  # 上限と downlevel の問合せの鍵の定数と一覧の所在と、本リポの現状の事実・現状の形（1/5）・値の鍵（2/5）・鍵の一覧と表の枠の試験（3/5）・機能一覧との突き合わせの検査（4/5）・完了の条件の確かめ（5/5）（TASK-1362）
├── docs/texture-format-query-contract.md  # テクスチャの形式の問合せの契約テストの所在と、本リポの現状の事実・現状の形（1/4）・試験用の device の形式の鍵の行（2/4）・契約テスト（3/4）・完了の条件の確かめ（4/4）（TASK-1314）・今の値の補い（base 70ab958）
├── docs/texture-format-features.md  # 形式ごとの能力の値の型と問合せの所在と、本リポの現状の事実・型と組み立ての規則（1/4）・能力の問合せの口の操作（2/4）・形式の鍵ごとの値と非対応の device の試験（3/4）・公開 API の検査の走査と完了の条件の確かめ（4/4）（TASK-2566）
├── docs/complex-types.md    # 複素数の値の型・並び・ホストのバイト列との変換の所在・値の型と並び（1/6）・用途の区分の名前と符号反転・共役・取り出しと組み立ての参照（2/6）・比較と加減乗除・絶対値の参照（3/6）・書いて読み戻した値と取り出しの一致の試験（4/6）・比較と数学の演算の試験（5/6）・公開 API の検査と完了の条件の確かめ（6/6）・段の表（TASK-2742）
├── docs/indirect-args-types.md  # 間接実行の引数の型の所在と、本リポの現状の事実・現状の形（2/6・3/6）・試験（4/6）・試験（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base dd1a116）（TASK-1878）・今の値の補い（base 70ab958）
├── docs/query-check.md       # 問合せの結果の配置と問合せの組・解決先の検査の所在と、本リポの現状の事実・現状の形（1/5）・現状の形（2/5）・対応するテスト・確かめ方・結果の配置と個数の上限の試験（3/5）・解決先の整列・範囲・長さの試験（4/5）・完了の条件の確かめ（5/5）・段の表（TASK-1877）
├── docs/query-set-types.md   # 問合せの組の型・操作の口・確かめた解決先の台帳の所在・型の動き・台帳・試験用の device の動き・試験（TASK-609）
├── docs/native-kernel-port.md  # N・G のカーネルを走らせる口の型と `Device::native_kernels`・試験用の device の答えの所在・型の動き・試験・確かめ方・出力の見方（TASK-933）
├── docs/metal-native-kernels.md  # Metal の N・G のカーネル 8 入口と投入の所在・束縛・動き・確かめ方（TASK-933）・出力の形の試験（4/5）・完了の条件の確かめ（5/5）
├── docs/device-custom-ports.md  # 利用者が実装した device を具体型へ戻す口（TASK-2929）の所在と動き・試験・custom の 3 つの行の能力の問合せの鍵と値と共通の検査（2/6）・Metal の返し（3/6）・Metal の device の要る試験（4/6）・公開の口だけから呼ぶ契約テスト（5/6）・完了の条件の確かめ（6/6）
├── docs/render-custom-ports.md  # 描画パイプラインと描画パスを利用者の具体型へ戻す行の能力の問合せ（TASK-867）の所在と動き・鍵と値と共通の検査と試験用の device の返し（1/4）・Metal の返しと device に触れない試験（2/4）・Metal の device の要る試験（3/4）・公開の口だけから呼ぶ契約テスト（3/4）・完了の条件の確かめ（4/4）
├── docs/capability-native-ports.md  # ネイティブの物を受け渡す 5 つの行の能力の問合せ（TASK-198）の所在と動き・鍵と値と共通の検査と試験用の device の返し（1/7）
├── docs/metal-native-handles.md  # Metal の背後実装の feature native-handles とネイティブの物を受け渡す 5 つの行の問合せの値（TASK-198）の所在と動き・feature と Metal の返し（2/7）・device のネイティブの物の取り出し（3/7）・ネイティブのテクスチャの取り込み（4/7）・ネイティブのバッファの取り込み（5/7）・device の要る試験（6/7）・完了の条件の確かめ（7/7）
├── docs/capability-webgpu-ports.md  # WebGPU の口に当たる能力の問合せの行の所在と現状の事実（TASK-155）・Metal の背後実装の返し（1/5）・Vulkan の背後実装の返し（2/5）・CUDA の背後実装の返し（3/5）・完了の条件の確かめ（5/5）
├── docs/capability-query-list.md  # 能力の一覧の問合せと Metal の背後実装の一覧・形式単位・表示先の鍵・上限（TASK-179）の所在と、本リポの現状の事実・鍵の一覧の識別と一覧の問合せ（1/4）・Metal の表示先の鍵の行（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base ebafd36d）・今の値の補い（base ac9dec9b）・今の値の補い（base f43f41b6）
├── docs/capability-requirements.md  # 能力の要求の宣言・パイプラインが持つ要求・要求を照らす共通の関数の所在と、本リポの現状の事実・要求の型と共通の関数（1/4）・パイプラインが持つ要求と compute の口（2/4）・描画のパイプラインの要求と描画の口（3/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い（base afd723c）・今の値の補い（base 8da468ea）（TASK-2961）
├── docs/artifact-cache-check.md  # 成果物キャッシュの照合の所在と、本リポの現状の事実・現状の形（2/8〜4/8）・試験（5/8・6/8）・確かめ（7/8）・完了の条件の確かめ（8/8）・今の値の補い（base 3e32680）（TASK-483）
├── docs/pipeline-cache-key.md  # 成果物のキャッシュキーの口（TASK-501）の所在と、本リポの現状の事実・キャッシュキーの口の既定（1/4）・Metal のキャッシュキー（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/dispatch-operand-check.md  # 引数の宣言の C4〜C8 を判定する純粋関数の所在・現状の振る舞い・対応するテスト・確かめ方・完了の条件の確かめ（4/4）（TASK-421・TASK-423）・現状と前提の確認（1/4）・C4 の容量不明・offset の試験（2/4）・alignment 0 の C5 の試験（3/4）・完了の条件の確かめ（4/4）（TASK-425）・C7 の実装（1/2）・統合テストと完了の条件の確かめ（2/2）（TASK-2952）・定数の C7 の試験（1/2）・完了の条件の確かめ（2/2）（TASK-424）・契約のエラー型への置き換え（1/2）・完了の条件の確かめ（2/2）（TASK-2951）・C7 の定数の文言と alignment の値の試験（TASK-476）
├── docs/declared-operand-check.md  # 引数の宣言の C1・C3 を判定する純粋関数の所在・現状の振る舞い（1/4）・C1 の件数の試験（2/4）・C3 の次元数の試験（3/4）・完了の条件の確かめ（4/4）（TASK-420）
├── docs/operand-check-composition.md  # 引数の宣言の C1・C3 と C4〜C8 を続けて判定する純粋関数の所在・所在と現状の振る舞い（1/6）・直接の呼び出しの試験（2/6）・検査が通る 6 通りの入力の試験（3/6）・同じ slot の宣言が複数あるときの C4（4/6）・複数の違反の順と重複した宣言の試験（5/6）・完了の条件の確かめ（6/6）（TASK-426）
├── docs/compute-operand-check-record.md  # 引数の宣言の C1〜C8 の外の crate からの試験と入力の対応の所在・入力と試験の対応（4/6）・完了の条件の確かめ（6/6）（TASK-771）
├── docs/operand-more-side-check.md  # 引数の宣言の C1・C3・C6 の多い側の入力と試験の対応の所在・入力と試験の対応（1/2）・完了の条件の確かめ（2/2）（TASK-475）
├── docs/dispatch-check-inputs.md  # dispatch の検査の入力の組と入力から契約の型の値を作る関数の所在・入力の組と当たる検査（1/2）・完了の条件の確かめ（2/2）（TASK-2944）
├── docs/dispatch-checked-default.md  # 投入の前の検査の既定の本体と上限を返す必須のメソッド `CommandQueue::max_buffer_bytes` の所在・上限を返す必須のメソッド（1/6）・既定の本体（2/6）・容量と上限の拒否の試験（3/6）・検査の順と受け渡しの試験（4/6）・試験用の device の queue の試験（5/6）・完了の条件の確かめ（6/6）（TASK-569）・今の値の補い（base f433877）
├── docs/parity-tool.md       # 結果の一致を確かめる共通の道具の所在・振る舞い・対応するテスト・閾値と範囲の扱い・確かめ方・今の値の補い（base e416527）（TASK-24）
├── docs/pixel-parity-tool.md # 画素の一致を確かめる共通の道具の所在・振る舞い・対応するテスト・確かめ方（TASK-26）
├── docs/parity-non-finite.md # 有限でない値の規則の所在・振る舞い・対応するテスト・確かめ方（TASK-25）
├── docs/parity-signed-zero-topk.md # ±0 の扱いと Top-k の規則の所在と、本リポの現状の事実・(1) の確かめ（2/6）・(2) の確かめ（3/6）・追加の入力の確かめ（4/6）・完了の条件の確かめ（6/6）・本リポでの反映の方針・今の値の補い（base 42731d8）・今の値の補い（base e416527）（TASK-976）
├── docs/cpu-ops-topk-order.md  # 部分 Top-k の並びの規則を出力に直に当てる試験の所在・並びの規則を出力に直に当てる試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 25d8dc2）・今の値の補い（base e416527）・今の値の補い（base 0f8b01c）・今の値の補い（base 2f35b9e）（TASK-2450）
├── docs/cpu-ops-topk-simd-bytes.md  # 部分 Top-k の SIMD 版と scalar 版の出力の一致の試験の所在・SIMD 版と scalar 版の出力をバイトの列で比べる試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 25d8dc2）・今の値の補い（base e416527）・今の値の補い（base 0f8b01c）・今の値の補い（base 2f35b9e）（TASK-2452）
├── docs/cpu-ops-topk-signed-zero.md  # 部分 Top-k の -0.0 の扱いの確かめの所在・scalar 版と SIMD 版に -0.0 の入力を当てる試験（1/4）・-0.0 を含む 5 ケースの入力とネイティブの参照（2/4）・照合の 20 行（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 0f8b01c）・今の値の補い（base 2f35b9e）・今の値の補い（base ac6d09a）（TASK-2451）
├── docs/cpu-ops-topk-sentinel.md  # 部分 Top-k の番兵の確かめの所在・番兵が現れる入力の試験（1/2）・完了の条件の確かめ（2/2）（TASK-2453）
├── docs/parity-element-rules.md # T-1 の要素ごとの規則の確かめの所在と、本リポの現状の事実・完了の条件の確かめ（6/6）・今の値の補い（base 3e32680）（TASK-975）
├── docs/parity-fallback-compare.md # 代わりの実行の結果の比べ方の所在・振る舞い・対応するテスト・本リポの現状の事実・完了の条件の確かめ（8/8）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 3e32680）（TASK-928）
├── docs/gemm-test-inputs.md  # GEMM の試験の入力と参照・母数の表・累積の順の対照・門の run の枠・完了の条件の確かめ（6/6）の所在・振る舞い・対応するテスト・本リポの現状の事実・今の値の補い（base 3e32680）（TASK-1005）
├── docs/parity-case-inputs.md  # 結果の一致の試験の共通の入力の所在・17 ケースの入力と参照の出力・追加の入力の振る舞い・対応するテスト・本リポの現状の事実・別 crate からの確かめ・完了の条件の確かめ（4/4）・今の値の補い（base e416527）・今の値の補い（base 0f8b01c）・今の値の補い（base 3e32680）・今の値の補い（base dd1a116）（TASK-977）
├── docs/parity-fallback-inputs.md  # 代わりの実行の試験の入力と CPU の参照の所在・`f16-fma`・`subgroup-sum`・`atomic-add` の入力と CPU の参照の振る舞い・出力の形の規則の試験・対応するテスト・本リポの現状の事実・完了の条件の確かめ（6/6）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 3e32680）（TASK-929）
├── docs/exec-skeleton-types.md  # 下-2 の公開の型の所在と、本リポの現状の事実・opt-in の印と経路・操作・理由の型（1/7）・経路の報告と結果の値の型（2/7）・列の渡し方の型（3/7）・下-2 の値と 7 つの入口（4/7）・opt-in の既定と呼び出しごとの上書きの試験（5/7）・理由の値の区別と f32 の非正規化数の項の試験（6/7）・完了の条件の確かめ（7/7）・今の値の補い（base c79863d）・今の値の補い（base 2f36d3d）・今の値の補い（base 48025c6）・今の値の補い（base c956c96）・今の値の補い（base 2373576）・今の値の補い（base 904126a）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 1dcd7241）（TASK-919）・device の形の 4 つの入口の補い（TASK-260）
├── docs/exec-route-choice.md  # 下-2 の経路の選び方の所在と、本リポの現状の事実・判定を受ける経路の選び方（1/5）・経路の報告を返す `query_route`（2/5）・能力の値・印・判定の全組み合わせの試験（3/5）・模擬の能力の値での `query_route` と入口の一致の試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 48025c6）・今の値の補い（base 2373576）・今の値の補い（base 904126a）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 1dcd7241）（TASK-920）・device の形の 4 つの入口の補い（TASK-260）
├── docs/exec-fault-injection.md  # 下-2 の試験用の口の所在と、本リポの現状の事実・試験用の feature と `Native` を外す口（2/6）・f32 の非正規化数の判定を差し込む口（3/6）・3 つの口を公開のパスから使う試験と使い方（4/6）・build-profiles と wasm-verify の feature の組（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）・今の値の補い（base 1dcd7241）（TASK-921）
├── docs/exec-length-check.md  # 下-2 の入口の長さの検査の所在と、本リポの現状の事実・入口の最初の長さの検査（1/4）・長さ 0 と出力の数 0 の入口経由の試験（2/4）・上限を差し替えた device とバイト数のあふれの入口経由の試験（3/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い（base 904126a）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）（TASK-924）
├── docs/exec-denormal-judgment.md  # 下-2 の f32 の非正規化数の判定の所在と、本リポの現状の事実・判定と操作・経路ごとの保持（1/6）・報告の資料の記述の項（2/6）・拒否した呼び出しと経路の無い呼び出しで試しの実行を流さない試験（3/6）・試しの実行の失敗をそのまま返す試験（4/6）・組み合わせの表の呼び出しの回数と判定できない経路を外す試験（5/6）・完了の条件の確かめ（6/6）・段の表・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）（TASK-925）
├── docs/native-probe.md      # f32 の小さな確かめを device で流す口（core の run_f32_probe）の所在・動き・試験・確かめ方・`Exec::probe` の配線（2/4）・Metal の device の要る試験（3/4）・完了の条件の確かめ（4/4）（TASK-1347）
├── docs/exec-cpu-route.md  # 下-2 の CPU の経路の所在と、本リポの現状の事実・host の列の長さと要素数の照合（1/4）・CPU の経路の f16 の積和（2/4）・入力の組と CPU の参照との比べの試験（3/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い（base dbbb5c0）（TASK-930）・subgroup の総和の host の列の長さと出力の数の照合（1/6）・CPU の経路の subgroup の総和（2/6）・CPU の経路の f32 の総和の非正規化数の判定（3/6）・入力の組と CPU の参照との比べの試験（4/6）・出力の sha256 の行（5/6）・完了の条件の確かめ（6/6）・段の表・今の値の補い（base 515bb19）（TASK-931）・atomic の加算の host の列の長さと出力の数の照合（1/4）・CPU の経路の atomic の加算と非正規化数の判定（2/4）・入力の組と CPU の参照との比べと出力の sha256 の行（3/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い（base 8e4b99b）（TASK-932）・device の形の 4 つの入口の補い（TASK-260）
├── docs/exec-device-cpu-route.md  # 下-2 の device の buffer の CPU の経路の所在・device の buffer の `f16_fma`（3/4）・device の buffer の `subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add`（4/4）・完了の条件の確かめ（4/4）・段の表（TASK-260）
├── docs/buffer-range-check.md  # バッファの引数検査の純粋関数の所在・現状の振る舞い・対応するテスト・確かめ方・境界の入力の試験・拒否のときの内容の不変の試験・完了の条件の確かめ（4/4）・今の値の補い（base 3e32680）（TASK-309 の 1/4〜4/4）
├── docs/buffer-usage-check.md  # 用途の 12 値の対応表と用途と操作の対応の検査の所在・現状の振る舞い・対応するテスト・確かめ方・読み戻しの元・upload の宛先・描画先からの写しの先の役割・今の値の補い（base 2847d3c）（TASK-1796）
├── docs/buffer-size-usage-query.md  # バッファの大きさ・用途の問合せの所在と、本リポの現状の事実・今の値の補い（base 3e32680）（TASK-310）
├── docs/buffer-slice.md      # バッファの部分範囲の型の所在・部分範囲の型と作る口（1/5）・確かめ方・入れ子の絞りと解放の後の型検査（2/5）・境界の入力の試験（3/5）・入れ子と全体の範囲の試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 801a89d）・範囲と全体を束縛の値へ写す口（6/6）（TASK-311）
├── docs/mapped-range.md      # 書き込み用のビューの型の所在・書き込み用のビューの型と長さ・空の判定（1/4）・確かめ方・範囲の絞り（2/4）・境界の入力と絞りの試験（3/4）・完了の条件の確かめ（4/4）（TASK-312）
├── docs/unsafe-policy.md     # unsafe の局所化・不変条件の書式・個数テストの枠の形・個数が変わるときの扱い・今の値の補い（base 55fd9c1）・今の値の補い（base 5fa953d）・今の値の補い（base ae152fb）・今の値の補い（base 2446902）（TASK-9）
├── docs/inventory-trace-check.md  # 一覧と項目の対応を確かめる検査の所在・検査のスクリプト・対応するテスト・確かめ方・追随分の取り込みの手順（TASK-16・TASK-17）
├── docs/implementation-scope.md  # 実装に含める範囲の決定の記録の所在と本リポの現状の事実（TASK-43）
├── docs/vulkan-operand-extraction.md  # Vulkan の成果物からオペランドの宣言を取り出す道具の所在と、本リポの現状の事実・置き場と有効になる条件・公開面・取り出す内容と対象・対象外の形と拒否する入力・振る舞いとテストの対応・確かめ方（TASK-98）・binding ごとの不明を返す関数・入口の名前で絞る関数（TASK-513）
├── docs/feature-gate-compile-check.md  # feature ゲートのコンパイル失敗の試験の所在と、本リポの現状の事実・段・CI への組み込み（3/4）・完了の条件の確かめ（4/4）・本リポでの反映の方針・依存の承認の件数の現状・アイテムへの差し替え（5/7・6/7）・完了の条件の確かめ（7/7）・今の値の補い（base 25d8dc2）・今の値の補い（base 3e32680）・今の値の補い（base 2847d3c）（TASK-233）
├── docs/contract-feature-check.md  # default feature とテスト・診断専用 feature の検査の所在と、本リポの現状の事実・現状と前提の確認（1/3）・実装（2/3）・CI への組み込み（3/3）・今の値の補い（base 25d8dc2）・今の値の補い（base eda0509）・今の値の補い（base 3cd4a0c）・今の値の補い（base 2847d3c）（TASK-226）
├── docs/profile-switch-check.md  # プロファイルの切替の検査の所在と、本リポの現状の事実・プロファイルの feature と crate の構成の試験（1/4）・プロファイルごとの試験の本数の検査（2/4）・CI への組み込み（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 25d8dc2）・今の値の補い（base 0f8b01c）（TASK-227）
├── docs/ext-interop-build-check.md  # ext-interop と片方の背後実装の組のビルドの確かめの所在と、本リポの現状の事実・現状と前提の確認（1/4）・実装（2/4）・テスト（3/4）・完了の条件の確かめと 3 構成の結果の記録（4/4）・依存の承認の件数の現状・今の値の補い（base 25d8dc2）・今の値の補い（base 3e32680）（TASK-231）
├── docs/all-features-link-check.md  # 全 feature の型検査と動的ロードの宣言の確かめの所在・手順と宣言の固定（1/2）・完了の条件の確かめ（2/2）（TASK-230）
├── docs/dx12-compute-check.md  # DX12 の compute に関する点検の記録の所在と、本リポの現状の事実・本リポでの反映の方針（TASK-236）
├── docs/ci-job-split.md      # CI の分け方の決定の記録の所在と、本リポの CI の現状の事実・今の値の補い（base d082bc1）・今の値の補い（base 55fd9c1）・今の値の補い（base 5fa953d）（TASK-18）・今の値の補い（base 3c5c6d1）・今の値の補い（base 7cb3d6e）
├── docs/ci-device-free-jobs.md  # 機材の要らないジョブの枠の所在と、本リポの現状の事実・枠の対象・分類（どのジョブに足すか）・実行場所・失敗したときの扱い・`ci.yml` が呼ぶ検査と make ターゲットの対応・`ci-frame-check`・規則とテストの対応・検査を足すときの手順・確かめ方・今の値の補い（base ed82c18）（TASK-112）・今の値の補い（base 80164f4）・`verify-macos` の測定の別 workspace（TASK-1008）・今の値の補い（base 5fa953d）・今の値の補い（`verify-macos` の `graphics` 無しの Metal の組）・今の値の補い（base 7cb3d6e）・`verify-macos` の公開面の WebGPU の名前の検査（TASK-155）
├── docs/wasm32-backend-check.md  # 背後実装の feature を付けた wasm32 の検査の所在・行の表・回帰テストとの対応・本リポの現状での実行結果・確かめ方（TASK-238 の 1/2）・依存グラフの記録と完了の条件の確かめ（2/2）・今の値の補い（base 3e32680）
├── docs/wasm32-compile-probe-check.md  # wasm32 のコンパイル試験の検査の所在と、本リポの現状の事実・wasm32 のコンパイル試験の検査と回帰テスト（1/4）・wasm-verify からの呼び出し（2/4）・CI への組み込み（3/4）・完了の条件の確かめ（4/4）（TASK-239）・試験の行と回帰テスト（1/2）・完了の条件の確かめ（2/2）（TASK-553）・検査の関数とハッシュの関数の行（TASK-479）・完了の条件の確かめ（TASK-479）
├── docs/wasm32-node-foundation.md  # wasm32 のビルドと Node での照合の土台の所在と、本リポの現状の事実・別 workspace `wasm/` の所在と検査の入口・glue 込みの量の測定・量の測定の記録（TASK-247 の 3/4）・完了の条件の確かめ（TASK-247 の 4/4）・Node での照合の土台・arm64 のジョブ・完了の条件の確かめ（6/6）・本リポでの反映の方針・今の値の補い（base 801a89d）・今の値の補い（base 5ea11ff）・今の値の補い（base 42731d8）・今の値の補い（base e416527）・今の値の補い（base 0f8b01c）・今の値の補い（base 2f35b9e）・今の値の補い（base 3e32680）・`make wasm-size` の export の確かめ（TASK-247 の 5/6）・量の測り直しの記録と完了の条件の確かめ（TASK-247 の 6/6）（TASK-22）・今の値の補い（base 3c5c6d1）
├── docs/wasm32-web-load-check.md  # web の出力を Node で読み込む検査の所在と、本リポの現状の事実・読み込みの枠と判定（1/4）・ビルドの経路（2/4）・make ターゲットと CI（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 801a89d）（TASK-248）・計算の 10 項目の呼び出しと戻りの判定（5/7）・`wasm-macos` ジョブでの本体の実行（6/7）・完了の条件の確かめ（7/7）・段（5/7〜7/7）
├── docs/wasm32-bundler-load-check.md  # bundler の出力を実際の bundler で読み込む検査の所在と、本リポの現状の事実・記録の所在・道具の導入（TASK-249）・`bundler` の出力の読み込みの検査（2/4）・`wasm-arm64` ジョブでの本体の実行（3/4）・完了の条件の確かめ（4/4）・段（1/4〜4/4）
├── docs/wasm32-glue-exports.md  # wasm32 の glue の export の所在と、本リポの現状の事実・行列積と ISA のビット（1/4）・要素ごとの演算（2/4）・部分 Top-k（3/4）・完了の条件の確かめ（4/4）（TASK-2957）
├── docs/wasm32-native-parity.md  # wasm32 とネイティブの出力の比べの所在と、本リポの現状の事実・入力とネイティブの参照を書き出す道具（1/5）・生成の入力の行と 2 つのビルド（2/5）・GEMM の 9 行（3/5）・出力の保存と数え直し（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 5ea11ff）（TASK-994）・Node での照合の部分 Top-k の種類（1/4）・部分 Top-k の入力とネイティブの参照（2/4）・部分 Top-k の 10 行（3/4）・完了の条件の確かめ（4/4）（TASK-996）・Node での照合の要素ごと演算の種類（1/4）・要素ごと演算の入力とネイティブの参照（2/4）・要素ごと演算の 8 行（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 42731d8）・要素ごと演算のネイティブの NEON の比べ（5/5）（TASK-997）・Node での照合の閾値の比べ（1/4）・閾値の比べと共通の道具の突き合わせ（2/4）・simd128 のビルドの `gemm_simd` の 3 行（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base e416527）・ネイティブの NEON の参照と `gemm_simd` の 3 行（5/5）（TASK-995）・Node での照合の特殊値の入力の種類（1/6）・GEMM の 14 ケースの入力と 2 つの参照（2/6）・要素ごと演算と部分 Top-k のケース（3/6）・特殊値の入力の比べと共通の道具の突き合わせ（4/6）・特殊値の入力の 68 行（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base 0f8b01c）・今の値の補い（base fbbd70d）・今の値の補い（base 2f35b9e）（TASK-999）・連鎖の比べ（TASK-1000）
├── docs/wasm32-stub-flow.md  # stub device の代表フローの確かめの所在と、本リポの現状の事実・native の単体試験（1/3）・wasm32 の Node での照合（2/3）・完了の条件の確かめ（3/3）（TASK-642）
├── docs/wasm32-operand-check.md  # 引数の宣言の検査の判定を wasm32 の glue から返す export の所在と、本リポの現状の事実・所在・符号化・判定の ID・export の振る舞い・試験・入力の表（2/4）・Node での比べ（3/4）・完了の条件の確かめ（4/4）（TASK-427）
├── docs/wasm32-build.md      # wasm32 向けの cdylib（`crates/wasm-abi`）の所在と scalar 版・simd128 版のビルド・2 版の判別と型・cfg の確かめ・現状の事実・CI への組み込み（TASK-237 の 1/4〜4/4）・simd128 の cfg の検査の CI での実行・完了の条件の確かめ（2/2）・今の値の補い（base ed82c18）・今の値の補い（base 2f35b9e）（TASK-2954）・依存の crate の rustdoc JSON での型の照合（1/3）・CI の deny ジョブでの本体の実行（2/3）・完了の条件の確かめ（3/3）（TASK-237）・今の値の補い（base 80164f4）
├── docs/cpu-ops.md           # 契約の crate の CPU の演算（`cpu_ops`）の所在と、型と scalar 版（1/5）・wasm32 の simd128 版（2/5）・CPU 参照と比べる試験（3/5）・版の選択の試験（4/5）・完了の条件の確かめ（5/5）・simd128 でないビルドの版（7/9）・simd128 の構成の試験の型検査と lint（8/9）・完了の条件の確かめ（9/9）・aarch64 の NEON 版（11/12）・完了の条件の確かめ（12/12）（TASK-1351）・部分 Top-k の 2 メソッドと番兵（1/3）・部分 Top-k を CPU 参照と比べる試験（2/3）・部分 Top-k の完了の条件の確かめ（3/3）・今の値の補い（base 25d8dc2）・今の値の補い（base 42731d8）・今の値の補い（base e416527）・今の値の補い（base 0f8b01c）・今の値の補い（base ed82c18）・今の値の補い（base 2f35b9e）・今の値の補い（base dd1a116）（TASK-1352）
├── docs/cpu-ops-surface-check.md  # 契約の crate の `cpu_ops` の公開の型と feature の有無の確かめの所在・feature `cpu-ops` を外した構成のコンパイル失敗の試験（1/4）・`contract-core` だけの組（2/4）・公開の型と trait の形の試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 25d8dc2）・今の値の補い（base 0f8b01c）・今の値の補い（base ed82c18）・今の値の補い（base 2f35b9e）（TASK-2457）
├── docs/cpu-ops-elementwise-check.md  # 要素ごとの演算の出力の全要素が書かれることの試験の所在・出力の全要素が書かれることの試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 25d8dc2）・今の値の補い（base 42731d8）・今の値の補い（base 0f8b01c）・今の値の補い（base 2f35b9e）（TASK-2455）
├── docs/cpu-ops-elementwise-special.md  # 要素ごとの演算の NaN・±Inf・±0 の確かめの所在・NaN・±Inf・±0 の入力を当てる試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base fbbd70d）・今の値の補い（base 2f35b9e）（TASK-2456）
├── docs/cpu-ops-gemm-scalar-rules.md  # 行列積の scalar 版の積和の順と特殊値の確かめの所在・積和の順と特殊値の入力の試験（1/2）・完了の条件の確かめ（2/2）（TASK-2445）
├── docs/cpu-ops-gemm-wasm-rules.md  # wasm32 の行列積の和の順の確かめの所在・語ごとのビットで比べる参照の種類（1/3）・和の順の参照と 9 行（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 8a43647a）（TASK-2447）
├── docs/cpu-ops-gemm-neon-rules.md  # 行列積の aarch64 の neon 版の和の順と k の端数の確かめの所在・和の順と k の端数の試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 8a43647a）（TASK-2446）
├── docs/cpu-ops-gemm-special.md  # 行列積の simd 版に NaN・±Inf・±0 の入力を当てる確かめの所在・NaN・±Inf・±0 の入力を当てる試験（1/2）・完了の条件の確かめ（2/2）（TASK-2448）
├── docs/cpu-ops-gemm-zero-dims.md  # 行列積の m・k・n に 0 を含む入力の確かめの所在・0 を含む入力の試験（1/4）・Node での照合の種類（2/4）・0 次元のケースと行（3/4）・完了の条件の確かめ（4/4）（TASK-2449）
├── docs/cpu-ops-chain-observation.md  # GEMM から部分 Top-k へ渡す連鎖の観測の試験の所在・連鎖の入力と 2 通りのスコアの 3 指標の試験（1/4）・境界の差を小さくした入力の試験（2/4）・完了の条件の確かめ（4/4）（TASK-998）・結果がスコア列だけで決まることの試験（TASK-2454）・完了の条件の確かめ（TASK-2454）
├── docs/test-frame.md       # 共通の試験の枠の所在と、本リポの現状の事実・置き場と有効になる条件・公開面・振る舞い・振る舞いとテストの対応・入れていないもの・確かめ方（TASK-23）
├── docs/test-frame-device-check.md  # 試験の枠が取った device を照らす口（TASK-2945）の所在と、本リポの現状の事実・照らす順と返す値（1/3）・Metal の宣言の試験（2/3）・食い違いと取れない device の試験（2/3 の続き）・完了の条件の確かめ（3/3）・段の表
├── docs/rerun-frame.md      # 流し直しの枠と前の記録と比べる道具の所在・振る舞い・対応するテスト・確かめ方・完了の条件の確かめ（8/8）・今の値の補い（base 5ea11ff）・今の値の補い（base 42731d8）・今の値の補い（base e416527）・今の値の補い（base 0f8b01c）・今の値の補い（base 3e32680）（TASK-29）
├── docs/route-evidence.md   # 経路の突き合わせの道具の所在と、本リポの現状の事実・値の型と 1 回の呼び出しの照合（1/4）・呼び出しの数え上げと試験の枠への受け渡し（2/4）・下-2 の経路の報告と模擬の呼び出しの突き合わせ（3/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い（base 2373576）（TASK-922）
├── docs/ptx-instruction-search.md  # PTX の命令の検索の道具の所在と、本リポの現状の事実・検索の関数（1/4）・手で書いた入力の試験（2/4）・結果を 1 行ずつ出す例（3/4）・完了の条件の確かめ（4/4）（TASK-100）
├── docs/metal-air-search.md  # Metal の中間表現の命令の検索の道具の所在・検索の規則・8 つの数の判定・確かめ方の手順・N・G のソースのオフラインのコンパイルと検索の試験（2/4）・実行時に書き出した binary archive の検索と判定の試験（3/4）・完了の条件の確かめ（4/4）（TASK-937）
├── docs/spirv-repro-check.md  # SPIR-V の出力の再現を確かめるスクリプトの所在と、使い方・標準出力の行の形・終了コードと標準エラー・一時ディレクトリの扱い・偽のコマンドで差し替える口と回帰テスト・本物のコマンドで流す例（TASK-99）
├── docs/public-name-check.md  # 公開 API の名前の検査の決定の記録の所在と、本リポの現状の事実（TASK-14・TASK-113）・決定表の語彙の検査（ソースの語・呼び出しと `DecisionInput` の公開フィールドの集合。TASK-142）・本リポでの反映の方針
├── docs/public-api-sdk-check.md  # 公開 API と共通の crate の依存にチップの SDK の crate が無いことの検査の所在・振る舞い・対応するテスト・確かめ方（TASK-13）
├── docs/doctest-error-code-check.md  # doctest の `compile_fail,E…` のエラーコードの照合の所在・振る舞い・回帰テスト・確かめ方・今の値の補い（base 801a89d）
├── docs/core-deps-check.md   # 共通の crate の外部依存の一覧の完全一致と feature の転送の検査の所在・照合の規則・対応するテスト・確かめ方・TASK-13 の検査との突き合わせ・完了の条件の確かめ（2/2）（TASK-258）
├── docs/exec-deps-check.md   # 下-2 の依存の向きの検査の所在・検査の本体（1/4）・回帰テストと向きの違う依存の陽性対照（2/4）・CI への組み込み（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 6b35dd9）・今の値の補い（base 48025c6）・今の値の補い（base f4b9d8f）・今の値の補い（base 2373576）・今の値の補い（base 904126a）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）（TASK-259）
├── docs/exec-surface-check.md  # 下-2 の走査の所在・下-2 のソースの環境変数・ファイルの読み取りの走査（1/6）・既定の feature の公開の面にある試験用の口の名前の走査（2/6）・操作を実行する関数の戻り値の型と一覧に無い公開の関数の走査（3/6）・一時 workspace を走査する口と実物の下-2 を写した変異体（4/6）・CI への組み込み（5/6）・完了の条件の確かめ（6/6）・段の表・今の値の補い（base f4b9d8f）・今の値の補い（base 2373576）・今の値の補い（base 904126a）・今の値の補い（base dbbb5c0）・今の値の補い（base 515bb19）・今の値の補い（base 8e4b99b）（TASK-923）
├── docs/public-api-wgpu-check.md  # 公開 API に wgpu の型が無いことの検査の所在・振る舞い・対応するテスト・確かめ方（TASK-10）
├── docs/public-api-contract-check.md  # 契約の crate の実物に当てた公開 API の検査の確かめの所在と、本リポの現状の事実・本番の feature の組と --all-features での wgpu 系の参照（1/4）・外部 crate の一覧とチップの SDK の型（2/4）・公開 API の検査の実行の記録（3/4）・外部 crate の一覧（4/4）・完了の条件の確かめ（4/4）・段の表・本リポでの反映の方針（TASK-253）
├── docs/compute-public-api-check.md  # compute の公開の型に当てた公開 API の検査の所在・対象の型と所在・検査ごとの走査の範囲・観測の記録・確かめ方（TASK-770）・今の値の補い（base 1fbb0c81）
├── docs/public-api-webgpu-check.md  # 公開 API の検査（TASK-241）の所在と、本リポの現状の事実・現状と前提の確認（1/6）・(1) の検査の実装（2/6）・(1) の検査の試験（3/6）・(2) の検査の実装と試験（4/6）・(3) の検査の実装と試験（5/6）・CI への組み込みと完了の条件の確かめ（6/6）・名前に WebGPU の語を含む公開の操作・型（TASK-155）・現状と前提の確認（1/4）・SubmitToken を受ける公開の口の検査の実装（2/4）・SubmitToken を受ける口の検査の試験（3/4）・未投入の印の試験（4/4）・完了の条件の確かめ（4/4）（TASK-313）・macOS の組でも流す（TASK-155 の 4/5）
├── docs/dep-graph-wgpu-check.md  # 依存グラフの wgpu 系 crate の検査の所在・出力の読み方・数え方の定義の所在と変える手順・確かめ方（TASK-11）
├── docs/profile-dep-graph-check.md  # 依存グラフのプロファイルごとの検査（CpuOnly・ComputeOnly の Metal の組と per-header feature）の所在・出力の読み方・数え方の定義の所在・陽性対照（一覧に 1 件足すと落ちることの確かめ）・確かめ方・完了の条件の確かめ（5/6）・プロファイルごとの件数の記録（6/6）（TASK-228）・現状と前提の確認（1/6）（TASK-229）・Graphics（Vulkan）の組の検査（2/6）・Graphics と相互運用の組の検査（3/6）・選んでいない SDK と比較基準の差の検査（4/6）・試験（5/6）・完了の条件の確かめと件数・差の記録（6/6）・今の値の補い（base 3e32680）（TASK-229）
├── docs/public-api-diff.md   # 公開 API の差分の道具の所在・2 つの JSON の作り方・流し方・振る舞いと対応するテスト・確かめ方・完了の条件の確かめ（5/5）（TASK-17）
├── docs/measurement-record.md  # 測定の記録の形式と置き場の決定の記録の所在と、本リポの現状の事実・本リポでの反映の方針（TASK-28）
├── docs/measurement-tool.md  # 性能を測る共通の道具の所在・本リポの現状の事実・形の設計（決定の記録のポインタと守る規約）・現状の形（3/8〜7/8・9/11・10/11）・完了の条件の確かめ（8/8）（TASK-27）・回の run_ids との突き合わせ（TASK-2947）・CPU の演算の時間を測る bin（TASK-2960）・本リポでの反映の方針・依存の承認の件数の現状・今の値の補い（base 3e32680）・今の値の補い（base d082bc1）・今の値の補い（base 55fd9c1）・今の値の補い（base 2847d3c）
├── docs/perf-gate-rule.md  # 性能の値を採る前の門の規則の所在と、本リポの現状の事実・段の表・門の規則（2/4）・試験（3/4）・完了の条件の確かめ（4/4）・本リポでの反映の方針（TASK-1026）
├── docs/perf-variation-rule.md  # 性能の判定の変動の幅の規則の所在と、本リポの現状の事実・形の設計（決定の記録のポインタと守る規約）・変動の幅の規則（3/6）・測り直しと判定不能の扱い（4/6）・再現の試験（5/6）・段の表・完了の条件の確かめ（6/6）・本リポでの反映の方針（TASK-1027）
├── docs/detection-counting.md  # 変異体の検出の結果を数える道具の所在と、本リポの現状の事実・段の表・変異体ごとの分類（1/4）・下限・上限とセルのラベル（2/4）・コマンドと境界の入力の試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 1b5ab17）・今の値の補い（base 55fd9c1）（TASK-1082）
├── docs/detection-aggregation.md  # 無害な変異体の検出の結果を数える道具の所在と、本リポの現状の事実・段の表・無害な変異体ごとの分類（1/6）・偽陽性率の下限・上限とラベル（2/6）・経路ごとの合算と全経路で未達の読み（3/6）・成功基準の集約と報告の書式（4/6）・集約を出すコマンドと境界の入力の試験（5/6）・完了の条件の確かめ（6/6）（TASK-1083）
├── docs/detection-manifest.md  # 変異体の一覧（TASK-1085）の所在と、本リポの現状の事実・一覧の型と JSON の書き出し・読み込み（1/6）・凍結の記録と一覧の SHA-256（2/6）・凍結の後の改変の検出（3/6）・件数と内訳・審査の記録・対象外の記録の検査（4/6）・検査のコマンドと合成の記入例と境界の入力の試験（5/6）・完了の条件の確かめ（6/6）
├── docs/detection-review.md   # 審査の確認の記録（TASK-1086）の所在と、本リポの現状の事実・審査の確認の記録の型と JSON の書き出し・読み込み（1/4）・4 種類・割り当ての内側・打ち切りの秒数・推測の記録の検査（2/4）・検査のコマンドと合成の記入例と見本の変異体の試験（3/4）・完了の条件の確かめ（4/4）
├── docs/detection-order.md    # 順序の記録（TASK-1087）の所在と、本リポの現状の事実・順序の記録の型と JSON の書き出し・読み込み（1/6）・順序の検査（2/6）・作業の場の記録・規則の型と見てはいけない物の混入の検査（3/6）・検査のコマンドと合成の記入例（4/6）・順序の逆転・混入・作り直しの見本と境界の入力の試験（5/6）・完了の条件の確かめ（6/6）
├── docs/detection-means-table.md  # 検出手段の一覧表（TASK-1084）の所在と、本リポの現状の事実・一覧表の型と 1 行の JSON（1/4）・測定ごとの台帳と適用範囲の読み出し（2/4）・期待との照らしとコマンドと境界の入力の試験（3/4）・完了の条件の確かめ（4/4）
├── docs/detection-d1.md  # 変異体の作業ツリーで cargo test を流す実行器（TASK-1090）の所在と、本リポの現状の事実・段の表・プロセスの監督（1/5）・試験の出力の読み取りと陽性の判定（2/5）・ビルドと試験の実行器と型で拒否の扱い（3/5）・判定を 1 行で出すコマンドと見本の変異体の試験（4/5）・完了の条件の確かめ（5/5）
├── docs/clock-resolution.md  # 時刻の分解能の測定（TASK-2950）の所在と、本リポの現状の事実・CPU の時計の分解能（1/4）・GPU の時計の分解能と記録・完了の条件の確かめ（4/4）
├── docs/metal-device-request.md  # Metal の背後実装の device の取得・診断・確保の所在・振る舞い・対応するテスト・確かめ方（TASK-158）・ハンドルの検証と `free` の無視の試験・今の値の補い（base d533488）・今の値の補い（base dd1a116）（TASK-317）・今の値の補い（base dd1a116、submit_many の検査の順）・今の値の補い（base ad1e625）・今の値の補い（base f433877）・今の値の補い（base da4f3d1）・今の値の補い（base 3cd4a0c）・別の device のバッファを渡した dispatch の拒否の試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 2e4bee0）・今の値の補い（base 6e269d6b）・今の値の補い（base 1f31a93）・今の値の補い（base 3ae802a0）・今の値の補い（base 1f797625）・今の値の補い（base 420345fa）
├── docs/metal-device-ownership.md  # Metal の背後実装の device の所有形態の所在と、`Imported` の取り込みと拒否（1/6）、`Shared` の共有（2/6）、`Imported` の device の要る試験（3/6）・`Shared` の device の要る試験（4/6）・背後実装の外から中身を読まないことの検査の試験（5/6）・完了の条件の確かめ（6/6）（TASK-170）
├── docs/metal-request-no-fallback.md  # Metal の背後実装の request の組み合わせの検査と失敗の伝播の試験（TASK-277）の所在と、本リポの現状の事実・組み合わせの検査と失敗の伝播の試験（1/2）・完了の条件の確かめ（2/2）・provider の request の呼び出しの数（3/5）・ほかの背後実装の provider の呼び出しが 0 回であることの試験（4/5）・完了の条件の確かめ（5/5）
├── docs/metal-profile-returns.md  # Metal の背後実装の `CpuOnly` の要求と鍵の一覧の外の機能 ID の返し（TASK-167）の所在と、本リポの現状の事実・`CpuOnly` の拒否と一覧の外の機能 ID（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/metal-compile-options.md  # Metal の `create_pipeline` のコンパイルのオプション（TASK-774）の所在と、本リポの現状の事実・オプション付きの入力の生成（1/3）・device の要る生成の試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base da4f3d1）・投入と CPU の参照との比べ・既定の `Msl` の比べ（TASK-487）・完了の条件の確かめ（TASK-487 の 2/2）
├── docs/metal-error-mapping.md  # Metal の背後実装の作成・提供しない操作のエラーの写し方（TASK-278）の所在と、本リポの現状の事実・device の要る試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/metal-unsupported-input.md  # Metal の対応しない入力の拒否の確かめ（TASK-244）の所在と、本リポの現状の事実・中身の整った入力の拒否（1/2）・確かめ方・完了の条件の確かめ（2/2）・`create_pipeline_checked` の拒否（TASK-488）・完了の条件の確かめ（TASK-488 の 2/2）
├── docs/metal-ext-accessors.md  # Metal の背後実装の拡張アクセサ（TASK-195）の所在と、本リポの現状の事実・4 つのアクセサの返り・device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-artifact-failure-check.md  # Metal の背後実装の MSL のコンパイルの失敗と無い入口名の返し（TASK-489）の所在と、本リポの現状の事実・compute の入口ごとの返しの試験と結果の名前の部品（1/3）・パイプライン状態の作成が失敗しうる入力の候補の試験と出力の行の形（2/3）・完了の条件の確かめ（3/3）
├── docs/metal-pipeline-reflection.md  # Metal のパイプラインの reflection の取り出し（TASK-493）の所在と、本リポの現状の事実・値の型と対応表（1/4）・reflection の取り出し（2/4）・device の要る試験（2/4・3/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い（base 3cd4a0c）
├── docs/metal-artifact-hooks.md  # Metal の成果物の検査の口（`artifact-inspection` の裏の `ArtifactHooks`）の所在と、本リポの現状の事実・共通の crate の口（1/8）・パスとファイルの部品（2/8）・Metal の上書き（3/8）・device の要る試験（3/8〜7/8）・完了の条件の確かめ（8/8）・段の表（TASK-492）・宣言つきで archive から作る口（TASK-497 の 1/6）
├── docs/metal-dispatch-record.md  # Metal の dispatch の記録（TASK-775）の所在と、本リポの現状の事実・記録の前の検査（1/5）・最後に使った投入と解放の保留（2/5）・記録と積み（3/5）・device の要る試験（4/5）・完了の条件の確かめ（5/5）・段の表・今の値の補い（base f433877）・今の値の補い（base 2847d3c）・今の値の補い（base 075fb6da）・今の値の補い（base 36d319c8）・今の値の補い（base 420345fa）
├── docs/metal-dispatch-checked.md  # Metal の投入の前の検査の上書き（TASK-436）の所在と、本リポの現状の事実・上書きの振る舞い（1/5）・宣言の照らしの関数の試験（2/5）・device の要る試験（3/5・4/5）・完了の条件の確かめ（5/5）・段の表・今の値の補い（base 2847d3c）
├── docs/metal-create-pipeline-checked.md  # Metal の背後実装の宣言とカーネル引数を突き合わせてからのパイプラインの生成（TASK-435）の所在と、本リポの現状の事実・2 つの入口の順・比べ・device に触らない試験・device の要る試験・完了の条件の確かめ（5/5）・コンパイルの数えと dtype の対応の全組の試験（TASK-570 の 1/4）・`MslWithOptions` の入力での C2 の試験（TASK-570 の 2/4）・完了の条件の確かめ（TASK-570 の 3/4）
├── docs/metal-constant-total.md  # Metal の定数の上限と合計の検査（TASK-431）の所在と、本リポの現状の事実・振る舞い・試験
├── docs/metal-function-constant-check.md  # Metal の必須の function constant の検査（TASK-490）の所在と、本リポの現状の事実・振る舞い・試験・実行時に受けた GEMM の入口の定数なしの入力の試験（2/3）・完了の条件の確かめ（3/3）
├── docs/metal-dispatch-check.md  # Metal の背後実装の dispatch の記録時の照らし（TASK-776）の所在と、本リポの現状の事実・dispatch_dims の 0 と上限の照らし（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/metal-dispatch-usage.md  # Metal の dispatch の束縛の用途の検査（TASK-1806）の所在と、本リポの現状の事実・束縛の用途の照らし（1/3）・用途の申告と申告のない操作の拒否の device の要る試験（2/3）・完了の条件の確かめ（3/3）・段
├── docs/metal-multi-dispatch-submit.md  # Metal で同じカーネルを N 回記録して 1 回で投入する試験（TASK-637）の所在と、本リポの現状の事実・流しの本体と CPU の参照（1/4）・N=1 と N=8 の device の要る試験（2/4）・N を増やす device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/metal-dispatch-bindings.md  # Metal の `dispatch_ex` の束縛と定数の渡し方の試験（TASK-433）の所在と、本リポの現状の事実・束縛・定数の渡し方の試験・2 つのフローの共通の本体・2 つのフローの共通の入力・参照・判定・device の要る試験・段の表
├── docs/metal-compute-rejections.md  # Metal の背後実装のロスト・能力不足・取り違えの後の compute の操作の試験の対応（TASK-784）の所在と、本リポの現状の事実・試験と入力の対応・確かめ方・完了の条件の確かめ（2/2）
├── docs/metal-dispatch-handle-check.md  # Metal の背後実装の dispatch に渡すハンドルの拒否の試験（TASK-434）の所在と本リポの現状・device の要る試験（1/3・2/3）・確かめ方・完了の条件の確かめ（3/3）・段
├── docs/metal-dispatch-limit-check.md  # Metal の `dispatch_checked` の上限ちょうどの束縛と上限超過の拒否の試験（TASK-495）の所在と本リポの現状・device の要る試験（1/2）・確かめ方・完了の条件の確かめ（2/2）・段
├── docs/metal-gemm-arm.md  # 測定の別 workspace の Metal 直接の GEMM の腕の crate（TASK-1008）の所在と、本リポの現状の事実・カーネルのソースの取得と照合（2/5）・Metal 直接の GEMM の腕（3/5）・門の run の device の試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base ae152fb）・今の値の補い（base 2847d3c）・今の値の補い（base e5572007）
├── docs/metal-coopmat-gemm-arm.md  # 測定の別 workspace の Metal 直接の cooperative matrix の GEMM の腕（TASK-1009）の所在と、本リポの現状の事実・MSL と起動の形（1/4）・metallib の作成と腕の手順（2/4）・門の run の device の試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 2847d3c）
├── docs/metal-source-gemm-arm.md  # 実行時に照らすソースの Metal 直接の GEMM の腕（TASK-1009）の所在と、本リポの現状の事実・取得の道具の 5 引数の形（5/7）・実行時に照らすソースの腕の手順（6/7）・門の run の device の試験（7/7）・完了の条件の確かめ（7/7）・今の値の補い（base 2847d3c）
├── docs/metal-kernel-accept.md  # 実行時に受けるカーネルの受け付けの道具（measure の crate）と、契約の crate の単体試験の GEMM・GEMM→加算→Relu・バッチの積和と部分 Top-k の device の要る試験（TASK-485）の所在と、本リポの現状・一覧のファイルの形（1/6）・一覧の 1 行の受け付け（2/6）・起動の形と CPU の参照（3/6）・契約の crate の単体試験の所在（4/6）・device の要る試験（4/6）・3/6 の口の移しの補い・バッチの積和と部分 Top-k（5/6）・完了の条件の確かめ（6/6）・今の値の補い（TASK-433 の試験）
├── docs/metal-msl-options-run.md  # 数学モードと関数の精度を付けた MSL の受け付けと投入（TASK-486）の所在と、本リポの現状・数学モードと関数の精度を付けた入力で一覧の全入口を受け付けるコマンド（1/5）・4 つのカーネルの照らし（2/5）・数学モード Safe の MSL と metallib の 17 ケース（3/5）・定数と精度を付けた作成と投入（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base c205da94）
├── docs/metal-checked-parity-run.md  # Metal の `create_pipeline_checked` の経路の 17 ケースと -0.0 の追加入力（TASK-978）の所在と、本リポの現状・純粋な部品（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/metal-options-coopmat-run.md  # Metal の協調行列の GEMM の MSL を `MslWithOptions`（`Safe`）の公開の口で流す試験（TASK-984）の所在と、本リポの現状・純粋な部品（1/4）・device の要る試験（2/4）・完了の条件の確かめ（4/4）
├── docs/metal-metallib-parity-run.md  # Metal の metallib の経路の 17 ケース（TASK-979）の所在と、本リポの現状・試験・完了の条件の確かめ
├── docs/metal-archive-repro.md  # Metal の binary archive の書き出しの再現の試験（TASK-497）の所在・部品と直列の試験（2/6）・4 プロセス同時 5 ラウンドの並行の試験（3/6）・差の位置の行とスレッド並列の試験（4/6）・既定の数学モードの観察（5/6）・出力の一致で判定する形（7/7）
├── docs/metal-pvrtc-create-check.md  # Metal の device で PVRTC の形式のテクスチャの作成を試みる試験の所在と、本リポの現状の事実・試験の振る舞い・確かめ（2/2）（TASK-1380）
├── docs/metal-offscreen-target.md  # Metal の背後実装の描画先の作成（TASK-377）の所在と、本リポの現状の事実・描画先の作成と描画の口（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 1f797625）・今の値の補い（base 78b65718）
├── docs/metal-offscreen-target-formats.md  # Metal の背後実装の `Bgra8Unorm`・`Rgba32Float` の描画先の作成の試験（TASK-380）の所在と、本リポの現状の事実・`Bgra8Unorm`・`Rgba32Float` の描画先の作成の試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-offscreen-sizes.md  # Metal の背後実装の `Rgba8Unorm` の描画先の大きさの作成の試験（TASK-381）の所在と、本リポの現状の事実・試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-offscreen-checks.md  # Metal の背後実装の描画先の作成の入力の検査と失敗の値（TASK-382）の所在と、本リポの現状の事実・入力の検査と失敗の値（1/6〜3/6）・device の要る試験（4/6）・4 GiB の 1 枚の試験（5/6）
├── docs/metal-offscreen-lost.md  # Metal の背後実装の模擬のロストの後の描画先の作成の試験（TASK-383）の所在と、本リポの現状の事実・模擬のロストの後の描画先の作成の device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-render-pipeline.md  # Metal の背後実装の描画のパイプラインの作成（TASK-842）の所在と、本リポの現状の事実・描画のパイプラインの作成（1/6〜3/6）・device の要る試験（4/6・5/6）・段の表・完了の条件の確かめ（6/6）
├── docs/metal-render-input-check.md  # Metal の描画パイプラインの生成の失敗の返りの確かめの所在と、本リポの現状の事実・中身の整った入力の拒否（1/2）・描画パイプラインの状態の生成の失敗の返り（1/2）・確かめ方・完了の条件の確かめ（2/2）（TASK-850）
├── docs/metal-render-encoder.md  # Metal の背後実装の描画の記録先（TASK-843）の所在と、本リポの現状の事実・描画先の表の項目と照らす部品・`create_render_encoder` の記録先の作成・`create_render_encoder_with_depth` の記録先の作成・device の要る試験（4/4）
├── docs/metal-render-draw.md  # Metal の背後実装の描画の記録（TASK-844）の所在と、本リポの現状の事実・照らす順と値の検査の部品（1/6）・`draw_ex` の記録（2/6）・`draw` の記録（3/6）・device の要る試験（4/6）・公開の口だけから呼ぶ契約テスト（5/6）・完了の条件の確かめ（6/6）・描画の slots の照らしの部品（TASK-432 の 1/4）・描画の記録への slots の照らしの接続（TASK-432 の 2/4）・slots の照らしの device の要る試験（TASK-432 の 3/4）・完了の条件の確かめ（slots の照らし）（TASK-432 の 4/4）
├── docs/metal-foreign-target.md  # Metal の別の device の描画先の拒否（TASK-384）の所在と、本リポの現状の事実・記録先の作成の拒否（1/3）
├── docs/metal-render-timestamp.md  # Metal の背後実装の描画パスのタイムスタンプの書き込みの照らす部品（TASK-865）の所在と、本リポの現状の事実・照らす順・確かめ方
├── docs/metal-render-fixed-state.md  # Metal の背後実装の描画パスの固定機能の状態（TASK-858）の所在と、本リポの現状の事実・ビューポートとシザー矩形の値の検査（1/4）・4 つの設定の操作の照らす順と Metal への設定（2/4）・device の要る試験（3/4）
├── docs/metal-capability-query.md  # Metal の背後実装の能力の問合せ（TASK-173）の所在と、本リポの現状の事実・能力の表と問合せ（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base c5c2151）・今の値の補い（base ebafd36d）・今の値の補い（base ac9dec9b）・今の値の補い（base f43f41b6）
├── docs/metal-family-answer.md  # Metal の背後実装の GPU family の問いの答えと能力の表の値（TASK-185）の所在と、本リポの現状の事実・問いの答えと能力の表の値（1/3）・答えを差し替えた device の試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base ebafd36d）
├── docs/metal-capability-probe.md  # Metal の背後実装の能力の問合せの probe（TASK-182）の所在と、本リポの現状の事実・登録の表と S3 を返す規則（1/4）・request の中の probe と接続（2/4）・device の試験（3/4）・完了の条件の確かめ（4/4）
├── docs/metal-capability-ledger.md  # Metal の背後実装の能力の問合せの実装台帳（TASK-147）の所在と、本リポの現状の事実・台帳の表と S4 を返す規則（1/3）・query・query_ex への接続と device の試験（2/3）・完了の条件の確かめ（3/3）
├── docs/metal-vulkan-only-feature-query.md  # Metal の背後実装の Vulkan 専用の 4 機能の問合せの値（TASK-1226）の所在と、本リポの現状の事実・Vulkan 専用の 4 機能の行（2/4）・device の要る試験（3/4）・今の値の補い（base ac9dec9b）・完了の条件の確かめ（4/4）・今の値の補い（base f43f41b6）
├── docs/metal-raster-feature-query.md  # Metal の背後実装のポリゴンの点の塗り・保守的ラスタライズの問合せの値の試験（TASK-1190）の所在と、本リポの現状の事実・2 機能の行（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段
├── docs/metal-polygon-line-query.md  # Metal の背後実装のポリゴンの線描きの問合せの値（TASK-1189）の所在と、本リポの現状の事実・行（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段
├── docs/metal-poll-lost.md  # Metal の背後実装の模擬のロストの後の `poll`・`poll_ex` の試験（TASK-593）の所在と、本リポの現状の事実・模擬のロストの後の `poll`・`poll_ex` の device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-capability-insufficient.md  # Metal の背後実装の能力不足の模擬と能力の要求の照らし（TASK-176）の所在と、本リポの現状の事実・能力不足の模擬の device の要る試験（1/6）・compute のパイプラインの生成（2/6）・dispatch の当て直し（3/6）・描画のパイプラインの生成（4/6）・公開の口からの実の不足（5/6）・完了の条件の確かめ（6/6）
├── docs/metal-error-values.md  # Metal の背後実装の能力の取得の失敗と確認済みの非対応の区別・診断・能力不足の照らす順（TASK-556）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/foreign-submit-token.md  # 別 device の `SubmitToken` の試験（TASK-353）の所在と本リポの現状・Metal の試験（1/6）・Vulkan の試験（2/6）・CUDA の試験（4/6）・完了の条件の確かめ（5/6）・CMD-26 に当たる Metal の結果と戻り値の型（TASK-2937）・CMD-26 に当たる Vulkan の結果と戻り値の型（TASK-2938）・CMD-26 に当たる CUDA の結果と戻り値の型（TASK-2939）
├── docs/metal-device-drop.md  # Metal の背後実装の device の破棄（TASK-189）の所在と、本リポの現状の事実・`Drop` の待ちと記録先の破棄（1/4）・明示の破棄（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 075fb6da）
├── docs/metal-allocate-sizes.md  # Metal の背後実装の確保と往復の大きさの試験（TASK-314）の所在と、本リポの現状の事実・確保と往復の大きさの試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-allocate-limit.md  # Metal の背後実装の確保の上限と模擬の OOM の後の継続の試験（TASK-315）の所在と、本リポの現状の事実・上限の確保の device の要る試験（1/3）・模擬の OOM の後の継続の device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/metal-gpu-timing-lost.md  # Metal の背後実装の模擬のロストの後の `gpu_timing` の試験（TASK-596）の所在と、本リポの現状の事実・模擬のロストの後の `gpu_timing` の device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-gpu-timing-dispatch.md  # Metal の背後実装の `dispatch_ex` を含む投入の `gpu_timing` の試験（TASK-596）の所在と、本リポの現状の事実・`dispatch_ex` を含む投入の `gpu_timing` の device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/metal-upload-download.md  # Metal の背後実装の `upload`・`download_*` の用途の検査（TASK-316）の所在と、本リポの現状の事実・`upload`・`download_*` の用途の検査（1/3）・用途の検査の device の要る試験（2/3）・完了の条件の確かめ（3/3）・用途で拒むときの下位の API の呼び出し・今の値の補い（base 420345fa）
├── docs/metal-buffer-copy-clear.md  # バッファのコピーとクリアの記録の操作と Metal の背後実装（TASK-610）の所在と、本リポの現状の事実・記録の操作の口（1/4）・Metal の記録と投入（2/4）・device の要る試験（3/4）・用途で拒むときの下位の API の呼び出し・完了の条件の確かめ（4/4）・今の値の補い（base 925c4f7）・今の値の補い（base 5b71dda）・今の値の補い（base fc164b7）・今の値の補い（base 420345fa）
├── docs/metal-cache-key-fields.md  # Metal のキャッシュキーの function constant の値と版の欄の試験（TASK-502）の所在と、本リポの現状の事実・キャッシュキーの function constant の値と版の欄の試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-metallib-repro.md  # Metal の metallib の作成の再現の試験（TASK-498）の所在・部品と直列の試験（1/4）・並行の試験（2/4）
├── docs/metal-device-lost.md  # Metal の背後実装の模擬のロストの後の操作の拒否と作り直し（TASK-186）の所在と、本リポの現状の事実・ロストの後の操作の拒否（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base c1cf679）・今の値の補い（base 3ae802a0）・今の値の補い（base 78b65718）・ロストの後の解放の保留の回収（TASK-322）・門で止めた投入と完了の callback を残した明示の破棄（TASK-281）・完了の条件の確かめ（TASK-281 の 3/4）
├── docs/metal-on-complete.md  # Metal の背後実装の完了の通知と検証の報告の受け口（TASK-595）の所在と、本リポの現状の事実・検証の報告の受け口の登録（1/3）・ロストの後の on_complete の device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/metal-download-async.md  # Metal の背後実装の `download_async`（TASK-318）の所在と、本リポの現状の事実・登録して戻る値とその場で呼ぶ値・配達の点・待ちの間の拒否と取り消し・破棄と `Drop` の値・試験の対応・確かめ方・段・完了の条件の確かめ（7/7）
├── docs/metal-runtime-error.md  # Metal の背後実装の `simulate_runtime_error`（TASK-280）の所在と、本リポの現状の事実・device の要る試験（2/3）・完了の条件の確かめ（3/3）・回収の前後の値と失敗の記録（TASK-562）・完了の条件の確かめ（TASK-562 の 2/2）
├── docs/metal-recovery-record.md  # Metal の回復の可否の試験と試験の対応（TASK-282）の所在・場面ごとの試験の表・確かめ方・完了の条件の確かめ（TASK-282 の 5/6）
├── docs/metal-fault-gate.md  # Metal の背後実装の試験用の門と遅延解放の試験（TASK-319）の所在と、本リポの現状の事実・門の仕込みと開け（1/4）・device の要る試験（2/4）・遅延解放の device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 6e269d6b）
├── docs/metal-release-backlog.md  # Metal の背後実装の解放の保留の数・件数の上限・回収の点（TASK-320）の所在と、本リポの現状の事実・解放の保留の数（1/3）・件数の上限・上限を超える負荷・回収の点の device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/metal-submission-state.md  # Metal の背後実装の投入状態と資源の寿命（TASK-321）の所在と、本リポの現状の事実・device の要る試験
├── docs/metal-wait-blocking.md  # Metal の背後実装の `wait_blocking`（TASK-594）の所在と、本リポの現状の事実・待つ前の照らしと返す値（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段・今の値の補い（base 3ae802a0）
├── docs/metal-completion-failures.md  # Metal の背後実装の完了不明の模擬（TASK-279）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-device-loss-detection.md  # Metal の背後実装の実際のデバイスロストの検出（TASK-192）の所在と、本リポの現状の事実・検出の判定と移し（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段
├── docs/metal-lost-pipeline.md  # Metal の背後実装のロストの後のパイプラインの生成とロストの理由（TASK-557）の所在と、本リポの現状の事実・ロストの後のパイプラインの生成と device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-texture-create.md  # Metal の背後実装のテクスチャの作成と問い合わせ（TASK-385）の所在と、本リポの現状の事実・テクスチャの作成と作成の鍵（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・Apple の family の無い device の作成の鍵（4/4）・16 ビット正規化 6 形式の作成と提供する形式の集合（TASK-1316 の 1/4）・BC 14 形式の作成と BC の性質の捕捉（TASK-1319 の 1/4）・ETC2・EAC 10 形式と ASTC 42 通りの作成（TASK-1320 の 1/4）・`Depth32FloatStencil8` の作成と depth-stencil 5 形式の写し（TASK-1321 の 1/4）
├── docs/metal-texture-destroy.md  # Metal の背後実装の描画先の破棄（TASK-387）の所在と、本リポの現状の事実・描画先の破棄の試験（1/5）・受け付けない handle の破棄の試験（2/5）・色と深度の組の破棄と識別子の払い出しの試験（3/5）・テクスチャの破棄の試験（4/5）・完了の条件の確かめ（5/5）
├── docs/metal-texture-copy-spec.md  # Metal の背後実装のコピーの指定の写し（TASK-388）の所在と、本リポの現状の事実・コピーの指定の写し（1/4）・device の表を引く照らし（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/metal-texture-format-query.md  # Metal の背後実装の形式の鍵の問合せの値（TASK-1315）の所在と、本リポの現状の事実・8 ビット系 15 形式の鍵の表（1/4）・15 鍵の値の device に触らない試験（2/4）・15 鍵の問合せと作成の device の要る試験（3/4）・完了の条件の確かめ（4/4）・段・32 ビット系・詰め形式 13 形式の鍵の表（TASK-1317 の 1/4）・32 ビット系・詰め形式 13 鍵の値の device に触らない試験（TASK-1317 の 2/4）・32 ビット系・詰め形式 13 鍵の問合せと作成の device の要る試験（TASK-1317 の 3/4）・完了の条件の確かめ（TASK-1317 の 4/4）・16 ビット系 15 形式の鍵の表と値の device に触らない試験（TASK-1316 の 2/4）・16 ビット系 15 鍵の問合せと作成の device の要る試験（TASK-1316 の 3/4）・完了の条件の確かめ（TASK-1316 の 4/4）・BC 14 形式の鍵の表と値の device に触らない試験（TASK-1319 の 2/4）・BC 14 鍵の問合せと作成の device の要る試験（TASK-1319 の 3/4）・完了の条件の確かめ（BC 系）・ETC2・EAC 10 形式と ASTC 42 組の鍵の表と値の device に触らない試験（TASK-1320 の 2/4）・ETC2・EAC 10 鍵と ASTC 42 鍵の問合せと作成の device の要る試験（TASK-1320 の 3/4）・完了の条件の確かめ（ETC2・EAC・ASTC）・depth-stencil 5 形式の鍵の表と値の device に触らない試験（TASK-1321 の 2/4）・depth-stencil 5 鍵の問合せと作成の device の要る試験（TASK-1321 の 3/4）・完了の条件の確かめ（depth-stencil）
├── docs/metal-query-set.md  # Metal の背後実装の問合せの組の作成・破棄・周期（TASK-609）の所在と、本リポの現状の事実・動き・作らない形・確かめ方・タイムスタンプの書き込みと投入での標本（3/6）・問合せの結果の解決と確かめていない解決先の拒否（4/6）・device の要る試験（5/6）・完了の条件の確かめ（6/6）
├── docs/cuda-device-request.md  # CUDA の背後実装の device の取得・診断・確保（TASK-160）の所在と、本リポの現状の事実・request の検査（1/5）・device の取得・診断・確保（2/5）・初期化の失敗の差し込み（3/5）・device の要る試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 1f31a93）
├── docs/cuda-request-no-fallback.md  # CUDA の背後実装の request の組み合わせの検査と、ほかの背後実装の provider を呼ばないことの試験（TASK-290）の所在と、本リポの現状の事実・組み合わせの検査の試験（1/3）・ほかの背後実装の provider を呼ばないことの試験（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-command-submit.md  # CUDA の背後実装の投入（TASK-604）の所在と、本リポの現状の事実・記録先の集合と submit（1/5）・投入の完了の問い合わせ（2/5）・複数の記録先の一括投入（3/5）・投入の device の要る試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 5b71dda）・今の値の補い（base 90b8b4e）・今の値の補い（base 25769d1）・今の値の補い（base 931ba492）・request で得た device の dispatch を含む投入の device の要る試験（6/7）・完了の条件の確かめ（7/7）
├── docs/cuda-create-pipeline.md  # CUDA の背後実装のパイプラインの生成（TASK-803）の所在と、本リポの現状の事実・入力の分類と配置の検査（1/4）・NVRTC のコンパイルとパイプラインの表（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 85bc0dbc）・今の値の補い（base bfd3834b）・今の値の補い（base 931ba492）・今の値の補い（base afd723c）
├── docs/cuda-buffer-pool.md  # CUDA の背後実装のバッファの再利用の一覧とゼロ化（TASK-340）の所在と、本リポの現状の事実・再利用の一覧とゼロ化（1/4）・境界の入力の試験（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 5b71dda）・今の値の補い（base 90b8b4e）・今の値の補い（base 931ba492）・今の値の補い（base 67dfc423）
├── docs/cuda-allocate-limit.md  # CUDA の背後実装の確保の上限と模擬の OOM の後の継続の試験（TASK-341）の所在と、本リポの現状の事実・上限の確保の device の要る試験（2/6・3/6）・模擬の OOM の後の継続の device の要る試験（4/6・5/6）・段・完了の条件の確かめ（1/6）
├── docs/cuda-capability-query.md  # CUDA の背後実装の能力の問合せ（TASK-175）の所在と、本リポの現状の事実・能力の表と問合せ（1/4）・能力の表の共通の規則の検査（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 2de25555）・今の値の補い（base 1f797625）・今の値の補い（base 1dcd7241）・今の値の補い（base 70e0edd8）・今の値の補い（base 0619894）・今の値の補い（base 743844ce）・今の値の補い（base ef3fa140）
├── docs/cuda-capability-probe.md  # CUDA の背後実装の能力の問合せの probe（TASK-184）の所在と、本リポの現状の事実・登録の表と S3 を返す規則（1/4）・request の中の probe と接続（2/4）・device の試験（3/4）・完了の条件の確かめ
├── docs/cuda-capability-list.md  # CUDA の背後実装の能力の一覧・形式単位・表示先の鍵・上限（TASK-181）の所在と、本リポの現状の事実・能力の一覧・形式単位・表示先の鍵の試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-decision-policies.md  # CUDA の能力の問合せの結果を決定表と 2 つの利用コードの模擬へ流す試験（TASK-1365）の所在と、本リポの現状の事実・能力の問合せの結果を利用コードの模擬へ流す試験（2/3）・段
├── docs/cuda-ext-accessors.md  # CUDA の背後実装の拡張アクセサ（TASK-197）の所在と、本リポの現状の事実・物理 GPU の識別子（1/4）・相互運用と故障の差し込みの口（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 788d89a）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 283f144）・今の値の補い（base 6e269d6）・成果物の検査の口（5/5）・段（5/5）
├── docs/cuda-import-semaphore-timeline.md  # CUDA の背後実装の timeline semaphore の取り込みの照らし（TASK-727）の所在と、本リポの現状の事実・ハンドルの照らしと試験（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-simulated-device-lost.md  # CUDA の背後実装の模擬のロスト（TASK-2934）の所在と、本リポの現状の事実・世代の読み方と `free` の照合（1/4）・模擬のロスト（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 283f144）・今の値の補い（base 931ba492）
├── docs/cuda-profile-returns.md  # CUDA の背後実装の `CpuOnly`・`Graphics` の要求と鍵の一覧の外の機能 ID の返し（TASK-169）の所在と、本リポの現状の事実・プロファイルと所有形態の組の拒否と一覧の外の機能 ID（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-device-drop.md  # CUDA の背後実装の device の破棄（TASK-191）の所在と、本リポの現状の事実・device の明示の破棄の口（1/5）・`Drop` の同期と解放（2/5）・明示の破棄（3/5）・device の要る試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 70ab958）
├── docs/cuda-device-reach.md  # CUDA の背後実装の device の口の到達（TASK-166）の所在と、本リポの現状の事実・compute の口（1/3）・確保と記録先の作成の device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 70ab958）
├── docs/cuda-create-pipeline-checked.md  # CUDA の背後実装の宣言を照らしてからのパイプラインの生成（TASK-457）の所在と、本リポの現状の事実・宣言を照らしてから作る口（1/4）・次元数の照らしと作成の失敗の受け渡し（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 85bc0dbc）・PTX の入力で宣言の照らしを通る device の要る試験（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base 8da468ea）
├── docs/cuda-declared-param-check.md  # CUDA の背後実装の宣言とカーネルの仮引数の照らし（TASK-458）の所在と、本リポの現状の事実・宣言と仮引数の数・大きさの照らし（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・`Ptx` の入力の C1・C3 の拒否の device の要る試験（4/4）
├── docs/cuda-upload-download.md  # CUDA の背後実装の upload・download_blocking の用途と範囲の検査（TASK-342）の所在と、本リポの現状の事実・用途の検査（1/4）・境界の入力の試験（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・読み戻しの待ちの間の拒否（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base e301ebdd）
├── docs/cuda-on-complete.md  # CUDA の背後実装の完了の通知と検証の報告の受け口（TASK-607）の所在と、本リポの現状の事実・検証の報告の受け口の登録（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・門で止めた投入に登録した callback の device の要る試験（4/5）・完了の条件の確かめ（5/5）
├── docs/cuda-fault-gate.md  # CUDA の背後実装の試験用の門（TASK-345）の所在と、本リポの現状の事実・門の仕込みと開け（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・解放の保留の数（4/6）・解放の保留の数の device の要る試験（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base 931ba492）
├── docs/cuda-copy-clear.md  # CUDA の背後実装のバッファのコピーとクリアの記録（TASK-624）の所在と、本リポの現状の事実・記録と投入と解放の保留（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 25769d1）・今の値の補い（base b1acf99）
├── docs/cuda-query-set.md  # CUDA の背後実装の問合せの組（TASK-623）の所在と、本リポの現状の事実・作成・破棄・種類・個数・周期と基準の event（1/6）・タイムスタンプの書き込みの記録と投入での積み込み（2/6）・問合せの結果の解決と確かめていない解決先の拒否（3/6）・`gpu_timing` の event の時刻（4/6）・device の要る試験（5/6）・完了の条件の確かめ（6/6）
├── docs/cuda-gpu-timing.md  # CUDA の背後実装の `gpu_timing` の返しを device で照らす試験（TASK-608）の所在と、本リポの現状の事実・試験と対応の頁（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-completion-failures.md  # CUDA の背後実装の完了不明の模擬（TASK-292）の所在と、本リポの現状の事実・device の要る試験（2/8・3/8）・実装の側の rustdoc（5/8）
├── docs/cuda-wait-blocking.md  # CUDA の背後実装の `wait_blocking`（TASK-606）の所在と、本リポの現状の事実・待つ前の照らしと待ちの部品（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・完了を確かめられなかった投入のバッファの保留（4/5）・完了の条件の確かめ（5/5）
├── docs/cuda-download-async.md  # CUDA の背後実装の `download_async`（TASK-344）の所在と、本リポの現状の事実・呼び出しの時点の値・駆動の点・待ちの間の拒否と取り消し・破棄と `Drop` の値・試験・完了の条件の確かめ
├── docs/cuda-poll.md  # CUDA の背後実装の `poll`・`poll_ex`（TASK-605）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-release-backlog.md  # CUDA の背後実装の解放の保留の数・ゼロ化の完了待ち・回収の点（TASK-346）の所在と、本リポの現状の事実・device の要る試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・門で止めた投入の device の要る試験（4/4）
├── docs/cuda-buffer-destroy.md  # CUDA の背後実装のバッファの明示の破棄の内部の入口（TASK-350）の所在と、本リポの現状の事実・手放しの行き先と次の一歩・破棄したバッファの扱いの device の要る試験（2/4）・使用中のバッファの破棄と `free` との違いの device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/cuda-zeroing-observation.md  # CUDA のゼロ化の完了待ちの数を読む試験（TASK-563）の所在と、本リポの現状の事実・所在・数える量・数える点・出力の行・device に触らない試験・device の要る試験・確かめ方
├── docs/cuda-handle-check.md  # CUDA の背後実装のハンドルの検証と `free` の無視（TASK-343）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-create-pipeline-ptx.md  # CUDA の背後実装の PTX の入力のパイプラインの生成（TASK-804）の所在と、本リポの現状の事実・PTX の入力の受け付けと NVRTC の呼び出し口（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 3dd568de）
├── docs/cuda-lost-release.md  # CUDA の背後実装の模擬のロストの後の解放の保留と回収（TASK-348）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2）・device の要る試験の強め（3/4）・完了の条件の確かめ（4/4）・3/4 の経過の照らしの点の補い
├── docs/cuda-error-mapping.md  # CUDA の背後実装のエラーの写し方（TASK-291）の所在と、本リポの現状の事実・受け付けない入力の理由と失敗の写し（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base f3990c4c）・今の値の補い（base 931ba492）・今の値の補い（base 80037e6b）
├── docs/cuda-error-values.md  # CUDA の背後実装の能力の取得の失敗と確認済みの非対応の区別（TASK-560）の所在と、本リポの現状の事実・device の要る試験（3/4）・段
├── docs/cuda-dispatch-record.md  # CUDA の背後実装の dispatch の記録と投入（TASK-805）の所在と、本リポの現状の事実・記録の時点の照らしと投入の門（1/4）・カーネルの起動と仮引数の照らし（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base e57d795）
├── docs/cuda-dispatch-check.md  # CUDA の背後実装の dispatch の記録時の照らし（TASK-806）の所在と、本リポの現状の事実・dispatch_dims の 0 と上限の照らし（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base e57d795）
├── docs/cuda-dispatch-usage.md  # CUDA の dispatch の束縛の用途の検査（TASK-1812）の所在と、本リポの現状の事実・束縛の用途の照らし（1/4）・段・用途の申告と申告のない操作の拒否の device の要る試験（2/4）・`UNIFORM` を申告したバッファをカーネルの引数で渡す device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/cuda-dispatch-handle-check.md  # CUDA の背後実装の dispatch に渡すハンドルの拒否の試験（TASK-456）の所在と、本リポの現状の事実・現状と前提の確認（1/4）・device の要る試験（2/4・3/4）・完了の条件の確かめ（4/4）・段
├── docs/cuda-compute-rejections.md  # CUDA の背後実装のロスト・能力不足・取り違えの後の compute の操作の試験の対応（TASK-814）の所在・試験と入力の対応・確かめ方・完了の条件の確かめ（2/2）
├── docs/cuda-device-lost.md  # CUDA の背後実装の模擬のロストの後の操作の拒否と作り直し（TASK-188）の所在と、本リポの現状の事実・ロストの後の操作の拒否（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・device の要る試験の強め（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 931ba492）
├── docs/cuda-lost-pipeline.md  # CUDA の背後実装の模擬のロストの後のパイプラインの生成とロストの理由（TASK-561）の所在と、本リポの現状の事実・ロストの後のパイプラインの生成と device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-sticky-error.md  # CUDA の背後実装の sticky error を受けたときのロストへの移し（TASK-194）の所在と、本リポの現状の事実・sticky error の判定とロストへの移し（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-sticky-buffer.md  # CUDA の背後実装の sticky error の差し込みの後のバッファの操作の試験の対応（TASK-564）の所在と、本リポの現状の事実・試験と入力の対応・完了の条件の確かめ（3/3）
├── docs/cuda-recovery.md  # CUDA の背後実装の誤りの後・ロストの後・実行時エラーの後の継続（TASK-294）の所在と、本リポの現状の事実・device の要る試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-capability-insufficient.md  # CUDA の背後実装の能力不足の模擬（TASK-178）の所在と、本リポの現状の事実・能力不足の模擬の device の要る試験（1/2）・完了の条件の確かめ（2/2）・パイプラインの生成の能力の要求の照らし（3/5）・dispatch の記録の当て直し（4/5）・完了の条件の確かめ（5/5）・段（3/5〜5/5）・今の値の補い（base 7cb3d6eb）・device が持たない機能を使う入力の生成（6/7）・完了の条件の確かめ（7/7）・段（6/7・7/7）
├── docs/cuda-ptx-run.md  # CUDA の背後実装の `Ptx` の入力のパイプラインの投入（TASK-524）の所在と、本リポの現状の事実・`Ptx` の入力のパイプラインの投入の device の要る試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 82eda4fd）
├── docs/cuda-coopmat-gemm.md  # CUDA の協調行列の GEMM の試験（TASK-88）の所在と、本リポの現状の事実・入力と参照（1/5）・確かめ方
├── docs/cuda-ptx-signed-zero-run.md  # CUDA の `Ptx` の経路の -0.0 の追加入力（TASK-981）の所在と本リポの現状・試験（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-submission-state.md  # CUDA の背後実装の投入状態と資源の寿命（TASK-347）の所在と、本リポの現状の事実・投入状態と資源の寿命の device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-cudac-flow.md  # CUDA の背後実装の `CudaC` の入力のフローの投入（TASK-525）の所在と、本リポの現状の事実・`CudaC` の入力のフローの device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-native-kernels.md  # CUDA の N のカーネル 4 入口と投入（TASK-952）の所在・入口と束縛・動き・確かめ方・G のカーネル 4 入口（2/4）・出力の形の試験（3/4）・完了の条件の確かめ（4/4）
├── docs/cuda-native-ptx-search.md  # CUDA の N・G の 8 入口の PTX の検索の対応表と期待の判定（TASK-956）の所在・対応表・判定・結果の行・試験（2/4）・NVRTC が出した PTX を検索する device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/cuda-cudac-options.md  # CUDA の背後実装のオプション付きの CUDA C（TASK-526）の所在と、本リポの現状の事実・渡す列・キー・拒否の値・試験・確かめ方・段
├── docs/cuda-fandhe-ai-kernels.md  # CUDA の文字列リテラルのカーネルの取り出しと実行の試験（TASK-527）の所在・外から渡す入力・取り出しと照らし・試験・出力の行・確かめ方・段
├── docs/cuda-multi-dispatch-submit.md  # CUDA で同じカーネルを N 回記録して 1 回で投入する試験（TASK-639）の所在と、本リポの現状の事実・CUDA C のカーネルと CPU の参照（1/4）・N=1 と N=8 の device の要る試験（2/4）・N を増やす device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/cuda-lost-reason.md  # CUDA の背後実装の明示の破棄と模擬のロストの通知の理由（TASK-293）の所在と、本リポの現状の事実・通知の理由の device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-pipeline-cache-key.md  # CUDA の背後実装のパイプラインのキャッシュキー（TASK-538）の所在と、本リポの現状の事実・版の問合せの保持とキーの組み立て（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・`Ptx` の `options_hash`（4/4）
├── docs/cuda-kernel-params.md  # CUDA の背後実装のカーネルの仮引数の位置と大きさの取り出し（TASK-532）の所在と、本リポの現状の事実・仮引数の位置と大きさの取り出し（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-ptx-reproduce.md  # CUDA の背後実装の PTX の再現の測定（TASK-536）の所在と、本リポの現状の事実・NVRTC を直接呼ぶ経路の再現の試験（1/2）・契約の `CudaC` の経路の試験（2/2）
├── docs/cuda-vulkan-external-memory-query.md  # CUDA の背後実装の Vulkan 専用の外部メモリの機能の問合せの値（TASK-1227）の所在と、本リポの現状の事実・外部メモリの 3 機能の行（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 1f797625）・表示の時刻の行・今の値の補い（base 1dcd7241）・今の値の補い（base ef3fa140）
├── docs/cuda-raster-blend-feature-query.md  # CUDA の背後実装のラスタライズ・ブレンドの 5 機能の問合せの値（TASK-1193）の所在と、本リポの現状の事実・5 機能の行（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-shader-misc-feature-query.md  # CUDA の背後実装の shader-misc の 6 機能の問合せの値（TASK-1170）の所在と、本リポの現状の事実・6 機能の行（1/6〜3/6）・device に触らない試験・volatile のカーネルを実行する device の要る試験（4/6）・6 機能の問合せの値を device で読む試験（5/6）・完了の条件の確かめ（6/6）・今の値の補い（`FEATURE_MEMORY_DECORATION_COHERENT` の行・7/7）
├── docs/cuda-subgroup-feature-query.md  # CUDA の背後実装の subgroup の 3 機能の問合せの値（TASK-1135）の所在と、本リポの現状の事実・3 機能の行（1/6〜2/6）・device に触らない試験・warp 組み込み関数のカーネルを実行する device の要る試験（4/6）・3 機能の問合せの値を device で読む試験（5/6）・完了の条件の確かめ（6/6）
├── docs/cuda-vendor-table-query.md  # CUDA の背後実装の資料を根拠にする能力の値（TASK-146）の所在と、本リポの現状の事実・資料を根拠にする行（3/6）・device に触らない試験（5/6）
├── docs/cuda-surface-query.md  # CUDA の背後実装の表示先の鍵の非対応の返し（TASK-203）の所在と本リポの現状・表示先の鍵の値と試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-broken-artifact.md  # 壊した binary archive・metallib の読み込みの観察（TASK-500）の所在と、本リポの現状の事実・壊し方・行の書式・`Reading` の純粋な部品（1/4）・binary archive の device の要る試験（2/4）・metallib の device の要る試験（3/4）
├── docs/metal-cache-check.md  # Metal の成果物キャッシュの照らしの試験（TASK-503）の所在と、本リポの現状の事実・試験の枠と device に触らない部品（1/8）・archive の破損の拒否と作り直し（2/8）・archive のキーの 3 欄の書き換えの拒否と作り直し（3/8）・数学モードの変更の拒否と取り違えの無さ（4/8）・options_hash から数学モードを落とした組み立ての対照（5/8）・metallib の経路（6/8）・完了の条件の確かめ（7/8）
├── docs/cuda-cache-check.md  # CUDA の背後実装の成果物キャッシュの照合（TASK-539）の所在と、本リポの現状の事実・成果物キャッシュの照合の device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-dispatch-extents.md  # CUDA の背後実装の dispatch の `offset` と定数の合計の照らし（TASK-454）の所在と、本リポの現状の事実・`offset` と定数の合計の照らし（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-empty-constant-offset.md  # CUDA の `dispatch_ex` の空の定数と `offset` の拒否の試験の対応（TASK-813）の所在と、本リポの現状の事実・試験と入力の対応（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-texture-create.md  # CUDA の背後実装のテクスチャの作成（TASK-409）の所在と、本リポの現状の事実・テクスチャの作成と破棄と作成の鍵（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-dispatch-checked.md  # CUDA の背後実装の `dispatch_checked` の宣言の照らしと `dispatch_ex` の呼び出しの数の試験（TASK-533）の所在と、本リポの現状の事実・`dispatch_ex` を数える包みと GEMM の M=0 の宣言の試験（1/2）・C5・C6・C7・C8 のあふれの違反の試験（2/2）
├── docs/cuda-dispatch-operand-check.md  # CUDA の背後実装の dispatch の宣言の照らしの device の要る試験（TASK-459）の所在と、本リポの現状の事実・容量不足の C4 と上限の C8 の試験（1/3）・存在しないハンドルを束縛した M=0 と C5〜C8 のあふれの試験（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-checked-entry-record.md  # CUDA の `create_pipeline_checked`・`create_pipeline_checked_with_requirements`・`dispatch_checked` の入口の入力と試験の対応（TASK-812）の所在・入口ごとの入力と試験の対応（4/6）・完了の条件の確かめ（6/6）
├── docs/cuda-entry-precheck.md  # CUDA の背後実装の入口名の事前検査（TASK-530）の所在と、本リポの現状の事実・判定の規則・拒否の値・試験・失敗の入力ごとの値の device の要る試験（3/4）・完了の条件の確かめ（4/4）・段
├── docs/vulkan-device-request.md  # Vulkan の背後実装の device の取得・診断（TASK-159）の所在と、本リポの現状の事実・request の検査（1/5）・device の取得と診断（2/5）・初期化の失敗の差し込み（3/5）・device の要る試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 048a922c）・今の値の補い（base 6c0ebb63）・今の値の補い（base b57d039）・今の値の補い（base 9f0e958）・今の値の補い（base 652158d）・今の値の補い（base 3fa3b4d）・今の値の補い（base a39582f）・今の値の補い（base 370c0e4）・今の値の補い（base fc164b7）・今の値の補い（base 420345fa）・今の値の補い（base 5ac58233）
├── docs/vulkan-command-submit.md  # Vulkan の背後実装の投入（TASK-598）の所在と、本リポの現状の事実・記録先の集合と submit（1/5）・投入の完了の問い合わせ（2/5）・複数の記録先の一括投入（3/5）・投入の device の要る試験（4/5）・完了の条件の確かめ（5/5）・段・今の値の補い（base 3fa3b4d）・今の値の補い（base 370c0e4）・今の値の補い（base fc164b7）・今の値の補い（base 8da468ea）・今の値の補い（base 5ac58233）
├── docs/vulkan-request-no-fallback.md  # Vulkan の背後実装の request の組み合わせの検査と、ほかの背後実装の provider を呼ばないことの試験（TASK-284）の所在と、本リポの現状の事実・組み合わせの検査の試験（1/3）・ほかの背後実装の provider を呼ばないことの試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 420345fa）
├── docs/vulkan-profile-returns.md  # Vulkan の背後実装の `CpuOnly` の要求と鍵の一覧の外の機能 ID の返し（TASK-168）の所在と、本リポの現状の事実・`CpuOnly` の拒否と一覧の外の機能 ID（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/vulkan-capability-query.md  # Vulkan の背後実装の能力の問合せ（TASK-174）の所在と、本リポの現状の事実・能力の表と問合せ（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base a39582f）・今の値の補い（base 23664f95）
├── docs/vulkan-capability-list.md  # Vulkan の背後実装の能力の一覧・形式単位・表示先の鍵・上限（TASK-180）の所在と、本リポの現状の事実・表示先の鍵の行とテクスチャの大きさの上限（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段
├── docs/vulkan-address-mode-query.md  # Vulkan の背後実装のアドレスモードの 2 機能の問合せの値（TASK-1196）の所在と、本リポの現状の事実・2 機能の行（1/2）・device の要る試験（1/2）・サンプラーの作成との整合の試験（2/2）・完了の条件の確かめ（2/2）・段
├── docs/vulkan-decision-policies.md  # Vulkan の能力の問合せの結果を決定表と 2 つの利用コードの模擬へ流す試験（TASK-1364）の所在と、本リポの現状の事実・能力の問合せの結果を利用コードの模擬へ流す試験（2/3）・段
├── docs/vulkan-buffer-pool.md  # Vulkan の背後実装のバッファの確保・再利用の一覧・ゼロ化（TASK-327）の所在と、本リポの現状の事実・確保の上限・確保・ゼロ化・再利用の一覧（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base fc164b7）・今の値の補い（base 420345fa）・今の値の補い（メモリ型の選び）
├── docs/vulkan-allocate-limit.md  # Vulkan の背後実装の確保の上限と模擬の OOM の後の継続の試験（TASK-328）の所在と、本リポの現状の事実・上限の確保の device の要る試験（1/3）・模擬の OOM の後の継続の device の要る試験（2/3）・完了の条件の確かめ（3/3）・段
├── docs/vulkan-upload-download.md  # Vulkan の背後実装の upload・download_blocking の範囲とあふれの検査（TASK-329）の所在と、本リポの現状の事実・境界の入力の試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base fc164b7）
├── docs/vulkan-handle-check.md  # Vulkan の背後実装のハンドルの検証と free の無視（TASK-330）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base fc164b7）
├── docs/vulkan-simulated-device-lost.md  # Vulkan の背後実装の模擬のロスト（TASK-2933）の所在と、本リポの現状の事実・世代の読み方（1/4）・模擬のロスト（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 3ae802a）・今の値の補い（base 8da468ea）
├── docs/vulkan-device-lost.md  # Vulkan の背後実装の模擬のロストの後の操作の拒否と作り直し（TASK-187）の所在と、本リポの現状の事実・ロストの後の操作の拒否（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段・今の値の補い（base 8da468ea）・今の値の補い（base 420345fa）・既存の試験との照合（TASK-335 の 1/4）・ロストの後の free の遅延解放の試験（TASK-335 の 2/4）
├── docs/vulkan-fault-gate.md  # Vulkan の背後実装の試験用の門（TASK-332）の所在と、本リポの現状の事実・門の仕込みと開け（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・解放の保留の数（4/6）・解放の保留の数の device の要る試験（5/6）・完了の条件の確かめ（6/6）
├── docs/vulkan-poll.md  # Vulkan の背後実装の `poll`・`poll_ex`（TASK-599）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/vulkan-on-complete.md  # Vulkan の背後実装の `on_complete`（TASK-601）の所在と、本リポの現状の事実・登録と駆動・ロストの後と `Drop`・検証の報告の受け口・試験（2/3）・完了の条件の確かめ（3/3）
├── docs/vulkan-wait-blocking.md  # Vulkan の背後実装の `wait_blocking`（TASK-600）の所在と、本リポの現状の事実・待つ前の照らしと待ちの部品（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段・今の値の補い（base 8da468ea）
├── docs/vulkan-copy-clear.md  # Vulkan の背後実装のバッファのコピーとクリアの記録（TASK-618）の所在と、本リポの現状の事実・記録と投入と解放の保留（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段
├── docs/vulkan-device-loss-detection.md  # Vulkan の背後実装の実際のデバイスロストの検出（TASK-193）の所在と、本リポの現状の事実・検出の判定と移し（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段
├── docs/vulkan-release-backlog.md  # Vulkan の背後実装の解放の保留の数・投入済みの表の件数・回収の点（TASK-333）の所在と、本リポの現状の事実・device の要る試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段・門で止めた投入の device の要る試験（4/4）
├── docs/vulkan-buffer-destroy.md  # Vulkan の背後実装のバッファの明示の破棄（TASK-337）の所在と、本リポの現状の事実・内部の入口と手放しの行き先（1/4）・破棄したバッファの扱いの device の要る試験（2/4）・使用中のバッファの破棄と `free` との違いの device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/vulkan-submission-state.md  # Vulkan の背後実装の投入状態と資源の寿命（TASK-334）の所在と、本リポの現状の事実・投入状態の試験の枠と Timeout の後の保留（1/6）・門を開けた後の Complete と回収（2/6）・poll_ex の間の保全（3/6）・submit しない記録先の破棄（4/6）・完了の条件の確かめ（6/6）・段
├── docs/vulkan-offscreen-target.md  # Vulkan の背後実装の描画先の作成（TASK-393）の所在と、本リポの現状の事実・描画先の作成と破棄（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段
├── docs/vulkan-offscreen-sizes.md  # Vulkan の背後実装の `Rgba8Unorm` の描画先の大きさの作成の試験（TASK-396）の所在と、本リポの現状の事実・試験（1/2）・確かめ方・完了の条件の確かめ（2/2）
├── docs/vulkan-offscreen-checks.md  # Vulkan の背後実装の描画先の作成の入力の検査と失敗の値の試験（TASK-397）の所在と、本リポの現状の事実・試験（1/4）・試験（2/4）・試験（3/4）・確かめ方・完了の条件の確かめ（4/4）
├── docs/vulkan-offscreen-lost.md  # Vulkan の背後実装の模擬のロストの後の描画先の作成（TASK-398）の所在と、本リポの現状の事実・所在・ロストの後の作成の返す値（1/2）・確かめ方・段・完了の条件の確かめ（2/2）
├── docs/vulkan-sampler-create.md  # Vulkan の背後実装のサンプラーの作成（TASK-404）の所在と、本リポの現状の事実・作成で照らす順と返す値（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 0970f0ec）
├── docs/vulkan-query-set.md  # Vulkan の背後実装の問合せの組（TASK-616）の所在と、本リポの現状の事実・作成で照らす順と返す値・タイムスタンプの書き込みと投入の動き・問合せの結果の解決と確かめていない解決先の拒否・device の要る試験（4/5）・完了の条件の確かめ（5/5）
├── docs/vulkan-texture-format-query.md  # Vulkan の背後実装のテクスチャの形式の鍵の値（TASK-1322）の所在と、本リポの現状の事実・捕捉と 8 ビット系 15 行の値・8 ビット系 15 鍵の問合せと作成の device の要る試験（4/6）・完了の条件の確かめ（6/6）・16 ビット系 15 形式の行（TASK-1323 の 1/4）・16 ビット系 15 鍵の値の試験（TASK-1323 の 2/4）・完了の条件の確かめ（TASK-1323 の 4/4）・32 ビット系・詰め形式 13 形式の行（TASK-1324 の 2/6）・32 ビット系・詰め形式 13 鍵の値の device に触らない試験（TASK-1324 の 3/6）・32 ビット系・詰め形式 13 鍵の問合せと作成の device の要る試験（TASK-1324 の 4/6）・完了の条件の確かめ（TASK-1324 の 6/6）・BC 系 14 形式の行と機能の有効化（TASK-1326 の 1/4）・BC 系 14 鍵の値の試験（TASK-1326 の 2/4）・完了の条件の確かめ（BC 系）・ETC2・EAC 10 形式と ASTC の LDR 28 鍵の行と機能の有効化（TASK-1327 の 2/6）・ASTC の Hdr 14 鍵の行と機能の有効化（TASK-1327 の 3/6）・ETC2・EAC・ASTC の値の試験（TASK-1327 の 4/6）・完了の条件の確かめ（ETC2・EAC・ASTC）・`R64Uint` の行と機能の有効化（TASK-1325 の 2/6）・`NV12`・`P010` の行と機能の有効化（TASK-1325 の 3/6）・深度・ステンシル 5 形式の行と形式の選び（TASK-1328 の 2/6）・`R64Uint`・`NV12`・`P010` の値の試験（TASK-1325 の 4/6）・完了の条件の確かめ（TASK-1325 の 6/6）・選んだ形式でのテクスチャの作成（TASK-1328 の 3/6）・深度・ステンシルの問合せと作成の試験（TASK-1328 の 4/6）・完了の条件の確かめ（TASK-1328 の 6/6）
├── docs/vulkan-texture-create.md  # Vulkan の背後実装のテクスチャの作成（TASK-400）の所在と、本リポの現状の事実・テクスチャの作成と作成の鍵（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/vulkan-texture-copy-spec.md  # Vulkan の背後実装のコピーの指定の写し（TASK-403）の所在と、本リポの現状の事実・写しの関数と試験（1/4）・device の表を引く照らし（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/vulkan-texture-destroy.md  # Vulkan の背後実装のテクスチャの破棄（TASK-402）の所在と、本リポの現状の事実・テクスチャの破棄と device の要る試験（1/4）・受け付けない handle の破棄と識別子の再利用の device の要る試験（2/4）・描画先の破棄のロストの後の device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/vulkan-shader-arith.md  # Vulkan の背後実装の f16・16bit storage・float の atomic の加算の有効化（TASK-942）の所在と、本リポの現状の事実・feature と有効にする機能の選び方（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/vulkan-offscreen-target-formats.md  # Vulkan の背後実装の `Bgra8Unorm`・`Rgba32Float` の描画先の作成の試験（TASK-395）の所在と、本リポの現状の事実・`Bgra8Unorm` の描画先の作成の試験（2/4）・`Rgba32Float` の描画先の作成の試験と公開の口の 2 形式の試験（3/4）・確かめ方・段
├── docs/vulkan-dispatch-checked.md  # Vulkan の背後実装の `dispatch_checked` の宣言の照らしと `dispatch_ex` の呼び出しの数の試験（TASK-449）の所在と、本リポの現状の事実・`dispatch_ex` を数える包みと device に触る陽性対照の試験（1/4）・容量不足の束縛の C4 と上限を超える宣言の C8 の device の要る試験（2/4）・存在しない BufferHandle を束縛した M=0 の拒否と C5〜C8 のあふれの device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/metal-run-procedure.md  # Metal の実機での試験の実行手順と、手順のスクリプト（metal-session.sh）の振る舞い・回帰テストとの対応（TASK-19）
├── docs/session-record.example.json  # 回ごとの記録のダミーの記入例（session-record-check の回帰テストが合格を確かめる）
├── docs/run-record.example.json  # run ごとの記録のダミーの記入例（書き出しの実物とバイト一致。perf-record-check の回帰テストが合格を確かめる）
├── docs/spec/                # private submodule（明示取得が必要）
└── scripts/                  # help / doctor / setup / check / verify / build-profiles / deny / measure-verify / baseline-verify / wasm-verify / wasm-size / test-wasm-size / wasm-build-check / test-wasm-build-check / wasm-backend-check / test-wasm-backend-check / wasm-compile-probe-check / test-wasm-compile-probe-check / deps-check / test-deps-check / inventory-trace-check / test-inventory-trace-check / session-record-check（make ターゲットなし）/ test-session-record-check / perf-record-check（make ターゲットなし）/ test-perf-record-check / record-summary（make ターゲットなし）/ test-record-summary / ci-frame-check / test-ci-frame-check / public-api-check / dep-graph-wgpu-check / test-dep-graph-wgpu-check / profile-dep-graph-check / test-profile-dep-graph-check / profile-dep-graph-positive-control / test-profile-dep-graph-positive-control / profile-test-count-check / test-profile-test-count-check / baseline-positive-control / test-baseline-positive-control / upper-layer-check / test-upper-layer-check / upper-source-check / test-upper-source-check / test-public-api-check / public-name-check / test-public-name-check / texture-format-key-check（make ターゲットなし）/ test-texture-format-key-check / feature-key-check / test-feature-key-check / public-api-webgpu-check / test-public-api-webgpu-check / public-api-sdk-check / test-public-api-sdk-check / doctest-error-code-check / test-doctest-error-code-check / core-deps-check / test-core-deps-check / exec-deps-check / test-exec-deps-check / exec-surface-check / test-exec-surface-check / public-api-diff（make ターゲットなし）/ test-public-api-diff / rerun-compare（make ターゲットなし）/ test-rerun-compare / spirv-repro-check（make ターゲットなし） / test-spirv-repro-check / wasm-node-check / test-wasm-node-check / wasm-web-load-check / test-wasm-web-load-check / wasm-bundler-load-check / test-wasm-bundler-load-check / metal-session（make ターゲットなし）/ test-metal-session / lib.sh
    └── hooks/                # secret-scan.sh / commit-msg-check.sh / test-hooks.sh（フック自体の回帰テスト）
```

依存の向きは contract → core / exec → core / upper → core, exec（spec BUILD-54〜58）。
公開名・下-1 のチップ別分割は未決のため、構成を変えたら本ツリーと委譲表を更新する。

## 委譲方針（必読）

main セッションは計画・委譲・レビュー・統合に徹し、ファイルの大量読み込み・横断検索・
外部仕様調査・コード作成は subagent へ委譲してコンテキスト消費を抑える。
詳細は [delegation.md](.claude/rules/delegation.md)（調査・設計）と
[delegation-impl.md](.claude/rules/delegation-impl.md)（作成・編集）を参照。

### パスベース切り替え表（要約）

| 対象 | 委譲先 |
| ---- | ------ |
| コード・構成の横断調査、`docs/spec` 参照（ポインタ表記） | explorer |
| Metal / Vulkan / CUDA / wgpu・依存候補の外部調査 | reference-researcher |
| `crates/core`・`crates/exec`・`crates/upper`・`crates/wasm-abi`・`baseline-wgpu/`・開発基盤（scripts / Makefile / CI） | core-builder |
| `crates/contract`（Metal / Vulkan / CUDA backend・FFI・CPU ISA） | backend-builder |
| テスト / 静的検査の実行と失敗解析 | test-runner |
| ベンチマーク・性能回帰 | bench-runner |
| レビュー / セキュリティ監査 | reviewer / security-auditor |
| lint 集計 / ドキュメント更新 | linter / docs-writer |

### model 配分

| 用途 | model |
| ---- | ----- |
| 複雑な横断判断・アーキテクチャ設計 | opus または fable（fable は特に大規模設計・横断判断の最上位 tier） |
| 調査・生成・実装・レビュー | sonnet |
| 機械的集計・lint・ドキュメント更新 | haiku |

## Sub-agents

| カテゴリ | subagent_type | model | 役割 |
| -------- | ------------- | ----- | ---- |
| research | explorer | sonnet | コードベース横断調査（読み取り専用） |
| research | reference-researcher | sonnet | 外部仕様・ライブラリ調査（読み取り専用） |
| implement | core-builder | sonnet | core / exec / upper・開発基盤の実装 |
| implement | backend-builder | sonnet | contract（Metal / Vulkan / CUDA backend・FFI・CPU ISA）の実装 |
| testing | test-runner | sonnet | `make verify` / `make deny` / `make check` と失敗解析 |
| testing | bench-runner | sonnet | ベンチマーク計測・性能回帰検出 |
| quality | reviewer | sonnet | P0/P1/P2 観点のコードレビュー |
| quality | security-auditor | sonnet | unsafe / FFI・秘密情報・spec 漏えい・サプライチェーン監査 |
| quality | linter | haiku | lint・整形の機械的確認 |
| docs | docs-writer | haiku | README・CLAUDE.md 等の更新 |

定義は `.claude/agents/<category>/<name>.md`。

## Rules

| ファイル | 内容 |
| -------- | ---- |
| [delegation.md](.claude/rules/delegation.md) | 調査・設計フェーズの委譲原則・パスベース切り替え・model 配分 |
| [delegation-impl.md](.claude/rules/delegation-impl.md) | 作成・編集フェーズの委譲マッピング・実装フロー |
| [coding-rust.md](.claude/rules/coding-rust.md) | Rust 規約（設計・unsafe / FFI・エラー・テスト） |
| [security.md](.claude/rules/security.md) | 秘密情報・メモリ安全性・OWASP Top 10 観点 |
| [spec-confidentiality.md](.claude/rules/spec-confidentiality.md) | private spec の機密保持（P0）・private spec 側の状態を公開側に書かない・公開 API の rustdoc に書いてよい振る舞いの範囲 |
| [dependency-policy.md](.claude/rules/dependency-policy.md) | 依存最小・wgpu 非依存・`=x.y.z` 固定・ユーザー承認制 |
| [japanese-style.md](.claude/rules/japanese-style.md) | 日本語出力スタイル |
| [conventional-commits.md](.claude/rules/conventional-commits.md) | Conventional Commits 規約（type / scope） |
| [code-comment-style.md](.claude/rules/code-comment-style.md) | コメント規約（役割・呼び出し文脈・SAFETY） |
| [out-of-scope-tracking.md](.claude/rules/out-of-scope-tracking.md) | スコープ外事項の Issue 追跡 |
| [act-on-findings.md](.claude/rules/act-on-findings.md) | 見つけた事項は後回しにせずその場で対応する・後に回してよい事情と、後に回すときの書き方（事情と再開の条件） |
| [makefile.md](.claude/rules/makefile.md) | Makefile は薄い入口・ターゲット増減の同期点・scripts 規約（`Makefile`・`scripts/*.sh` 編集時のみ読み込み） |
| [github-actions.md](.claude/rules/github-actions.md) | 既存ジョブへ検査を足すときの枠・runner 方針・必須チェック（ruleset 登録の 10 件）と集約ジョブ `ci-complete`・発火条件・ジョブ追加チェックリスト・キャッシュ方針（`.github/workflows/**` 編集時のみ読み込み） |
| [git-hooks.md](.claude/rules/git-hooks.md) | lefthook のフック方針（pre-commit 1 秒未満・重い検査や CI 重複は CI へ。`lefthook.yml`・`scripts/hooks/` 編集時のみ読み込み） |
| [contract-shaping-escalation.md](.claude/rules/contract-shaping-escalation.md) | 形を決めるタスクでのオーナー判断の伺い方（伺いは summary に残す）・spec 側への差し戻しの提案手順（spec 配下を書き換えない） |
| [poc-carry-over.md](.claude/rules/poc-carry-over.md) | PoC の隔離 workspace から持ち込むときの守り方（依存グラフに足場 0 件・記録を写さない・測定 → 製品の一方向。区分の正は private spec） |
| [private-context.md](.claude/rules/private-context.md) | 自動実装のエージェントが TASK の材料を読む置き場（`.git` の中の抜粋）・無ければ止める・spec リポへ書き込まない・公開側に書き写さない・親を閉じるコメントの形（P0） |

## Current Skills

`skills-lock.json` で管理し、`update-external.yml` が日次で追従 PR を作成する。
手動で更新する場合は `skills` CLI をバージョン固定で実行する（`npx --yes "skills@<X.Y.Z>" add ...`。
未固定の `npx skills add` は使わない。固定版は `init-claude` / `update-claude` スキルの「skills CLI のバージョン固定と更新手順」節に合わせる）。

### Fandhe-AI/agent-cli-skills（ワークフロー）

| スキル | 用途 |
| ------ | ---- |
| create-commit | Conventional Commits 形式のコミット作成 |
| create-pr | PR 作成（OWASP チェック込み） |
| create-issue / create-issue-tree / update-issue-tree | Issue・Issue ツリーの作成と棚卸し |
| create-plan | 実装計画の作成（`_/local-plans/`） |
| implement-issue / implement-issue-tree | Issue 単体実装 / ツリー並列実装 |
| implement-review / implement-review-pr | ローカル diff / PR のレビュー |
| comment-code | code-comment-style に従ったコメント補強 |
| update-docs | CLAUDE.md の更新 |
| init-claude / update-claude | `.claude/` 体系の初期化 / 差分充実 |
| setup-repo-guards | CI ガード・branch protection 導入 |
| contribute-skill | スキル改修の upstream 貢献 |

### Fandhe-AI/agent-reference-skills（リファレンス）

| スキル | 用途 |
| ------ | ---- |
| apple-silicon / apple-graphics | Metal・MSL・MPS / Core Animation 等 |
| nvidia-cuda / dgx-spark | CUDA・PTX・CUTLASS / DGX Spark |
| windows-graphics-media | Direct3D・DXGI 等 |
| rust | Rust 言語・Cargo |
| fandhe-ai / fandhe-db | 上位ライブラリ（利用側）のリファレンス |
| make / lefthook / editorconfig / commitlint | 開発基盤ツール |
| github-docs | GitHub API・Actions |
| anthropic-claude-code / openai-codex | エージェント CLI |

## Conventions

- **日本語**: やりとり・報告・コメント・コミット本文は日本語（[japanese-style](.claude/rules/japanese-style.md)）
- **Conventional Commits**: `scripts/hooks/commit-msg-check.sh` が commit-msg フックと CI（PR タイトル）で検証。`--no-verify` によるバイパス禁止
- **private spec**: `docs/spec` の本文をコード・ドキュメント・Issue・PR・コミットへ転記しない。参照は ID・パスのポインタ表記（[spec-confidentiality](.claude/rules/spec-confidentiality.md)）。自動実装のエージェントは TASK の材料を `.git` の中の抜粋から読む（[private-context](.claude/rules/private-context.md)）
- **依存**: 追加・更新はユーザー承認＋ `=x.y.z` 完全固定。wgpu 系を導入しない（[dependency-policy](.claude/rules/dependency-policy.md)）
- **unsafe / FFI**: backend・`cpu_ops` の NEON の module・比較の腕の crate（`baseline-wgpu/crates/`・`measure/crates/`）に閉じ込め、`// SAFETY:` 必須、公開 API は safe（比較の腕の crate の、実行時に受けたカーネル・シェーダーを走らせる入口は橋の module の中の `unsafe fn` でよい）（[coding-rust](.claude/rules/coding-rust.md)）。ネイティブの物を受け渡す口は、既定で無効の feature `native-handles` の裏の `unsafe fn` に限り公開してよい（[coding-rust](.claude/rules/coding-rust.md)）
- **コマンド契約**: 処理の実体は `scripts/`、`Makefile` は 1 行呼び出しのみ。ターゲット変更時は `scripts/help.sh` も更新。ローカル・hooks・CI は同じ `make check` を共有する
- **品質ゲート**: `make check`（editorconfig-checker + shellcheck）・`make verify`（fmt --check / clippy -D warnings / test。`cargo test` の 1 回だけ試験の枠の記録を一時ディレクトリへ書かせ、集計の表を標準出力〔CI ではジョブのログ〕に出して消す）・`make darwin-clippy`（macOS 向け `aarch64-apple-darwin` の clippy を Linux でも流す型検査。workspace の `--all-features` と契約の crate の `backend-metal` だけの組の 2 回。`rustup target add aarch64-apple-darwin` が要る。CI の `verify` ジョブが呼ぶ）・`make deny`（cargo-deny + workspace の path が `crates/` の外を指さないことの検査 + `measure/`・`baseline-wgpu/`・`wasm/` の cargo-deny と `baseline-wgpu/`・`wasm/` の deps-check + 製品の依存グラフの wgpu 系 crate の検査〔`dep-graph-wgpu-check.sh`〕 + 契約の crate のプロファイルごとの依存グラフの検査と陽性対照〔`profile-dep-graph-check.sh`・`profile-dep-graph-positive-control.sh`〕。jq・python3・git が要る）・`make deps-check`（依存の `=x.y.z` 完全固定と承認の記録との一致の検査。CI の `deny` ジョブが `make deny` に続けて呼ぶ）。`scripts/deps-check.sh` を変更したら `make test-deps-check`（回帰テスト）も通す（`--allow-path-root <dir>` は別 workspace から製品の crate への path だけを免除する明示のオプションで、`wasm/`・`measure/`・`baseline-wgpu/` の検査が使う）。`wasm/` または `scripts/wasm-verify.sh` を変更したら `make wasm-verify`（wasm/ の fmt / clippy / test / wasm32 の build / `crates/core` と `crates/contract` の試験の wasm32 型検査 / `crates/contract` の試験の wasm32 の simd128 の構成の clippy（`-D warnings`） / wasm32 のコンパイル試験の検査〔`scripts/wasm-compile-probe-check.sh`〕 / `crates/` の simd128 の cfg の検査〔`scripts/wasm-build-check.sh --cfg-only`〕 / 依存の検査。CI の `deny` ジョブが呼ぶ）も通す。`scripts/wasm-size.sh` を変更したら `make test-wasm-size`（合成の入力と偽のコマンドの回帰テスト。CI の `deny` ジョブが呼ぶ）も通す。CI の `check` / `verify` / `deny` ジョブも同じ `make` ターゲットを呼ぶ。`scripts/inventory-trace-check.sh` を変更したら `make test-inventory-trace-check`（合成 fixture の回帰テスト。CI の `test-hooks` ジョブが呼ぶ）も通す。`make inventory-trace-check` は手元だけの検査で、`docs/spec` の取得が要り CI には組み込んでいない。`scripts/texture-format-key-check.sh` を変更したら `make test-texture-format-key-check`（合成の入力の回帰テスト。CI の `test-hooks` ジョブが呼ぶ）も通す。実物の入力での検査は手元だけで、`docs/spec` の取得が要り CI には組み込んでいない。`scripts/feature-key-check.sh` を変更したら `make test-feature-key-check`（合成の入力の回帰テスト。CI の `test-hooks` ジョブが呼ぶ）も通す。`make feature-key-check` は手元だけの検査で、`docs/spec` の取得が要り CI には組み込んでいない。`scripts/session-record-check.sh` を変更したら `make test-session-record-check`（合成 fixture の回帰テスト。CI の `test-hooks` ジョブが呼ぶ）も通す。`scripts/perf-record-check.sh` を変更したら `make test-perf-record-check`（合成 fixture の回帰テスト。CI の `deny` ジョブが呼ぶ。`measure/crates/perf/tests/repeat.rs` が実物の出力を通す）も通す。`scripts/metal-session.sh` を変更したら `make test-metal-session`（偽のコマンドで macOS のコマンドを差し替える回帰テスト。CI の `test-hooks` ジョブが呼ぶ）も通す。`scripts/record-summary.sh` または `scripts/verify.sh` を変更したら `make test-record-summary`（合成の部品と偽の cargo の回帰テスト。CI の `test-hooks` ジョブが呼び、`test-hooks-macos` ジョブでは標準の bash 3.2 で直接実行する）も通す。`scripts/ci-frame-check.sh` または `.github/workflows/ci.yml` を変更したら `make ci-frame-check` と `make test-ci-frame-check`（合成 fixture の回帰テスト）も通す（どちらも CI の `deny` ジョブが呼ぶ）。`make public-api-check` と `make test-public-api-check` は CI の `deny` ジョブが呼ぶ。`scripts/public-api-check.sh` を変更したら `make test-public-api-check`（合成 JSON と一時 workspace の実物の rustdoc の JSON の回帰テスト）も通す。`scripts/public-api-sdk-check.sh` を変更したら `make test-public-api-sdk-check`（合成 JSON・合成 metadata・偽のコマンドと一時 workspace の実物の回帰テスト。CI の `deny` ジョブも呼ぶ）も通す。`make public-api-sdk-check` は CI の `deny` ジョブが呼ぶ。`scripts/doctest-error-code-check.sh` を変更したら `make test-doctest-error-code-check`（依存の無い一時 crate の回帰テスト。CI の `deny` ジョブが本体 `make doctest-error-code-check` と合わせて呼ぶ。`RUSTC_BOOTSTRAP=1` は doctest を流す cargo にだけ付け、stable の rustdoc が照らさない `compile_fail,E…` のコードを照合する）も通す。`scripts/core-deps-check.sh` を変更したら `make test-core-deps-check`（合成 metadata・偽のコマンドと一時 workspace の実物の cargo metadata の回帰テスト）も通す（CI の `deny` ジョブが `make core-deps-check` と合わせて呼ぶ。回帰テストは TASK-13 の検査〔`public-api-sdk-check.sh`〕との突き合わせも流す）。`scripts/exec-surface-check.sh` を変更したら `make test-exec-surface-check`（合成の入力と実物の `crates/exec` を写した変異体、実物の下-2 を写した一時 workspace の変異体、合成の rustdoc の JSON による既定の feature の公開の面の名前と操作を実行する関数の戻り値の型・一覧に無い公開の関数の回帰テスト。CI の `deny` ジョブが本体 `make exec-surface-check` と合わせて呼ぶ）も通す。`scripts/exec-deps-check.sh` を変更したら `make test-exec-deps-check`（合成の metadata・tree、偽のコマンドと一時 workspace の実物の cargo metadata / cargo tree の回帰テスト。CI の `deny` ジョブが本体 `make exec-deps-check` と合わせて呼ぶ）も通す。`scripts/public-api-webgpu-check.sh` を変更したら `make public-api-webgpu-check`（CI の `deny` ジョブと `verify-macos` ジョブが呼ぶ）も通す。`scripts/public-api-check.sh` の `--without-feature` を変更したときも同じ。`make public-name-check` と `make test-public-name-check` は CI の `deny` ジョブが呼ぶ。`scripts/public-api-webgpu-check.sh` を変更したら `make test-public-api-webgpu-check`（ダミーの語の合成 JSON と一時 workspace の実物の rustdoc の JSON の回帰テスト。CI の `deny` ジョブが呼ぶ）も通す。`scripts/public-name-check.sh` を変更したら `make test-public-name-check`（ダミーの語の合成 JSON と、一時 workspace の実物の rustdoc の JSON の回帰テスト）も通す。`scripts/dep-graph-wgpu-check.sh` を変更したら `make test-dep-graph-wgpu-check`（合成 JSON・合成 tree と一時 workspace の実物の cargo metadata / cargo tree の回帰テスト。CI の `deny` ジョブが呼ぶ）も通す。`scripts/profile-dep-graph-check.sh` を変更したら `make test-profile-dep-graph-check`（合成 tree・偽のコマンドと一時 workspace の実物の cargo tree の回帰テスト）も通す（`make profile-dep-graph-check` は `make deny` が呼ぶので、CI の `deny` ジョブの `make deny` の中で流れる。回帰テストは CI のジョブからは呼ばず手元で流す）。`scripts/profile-dep-graph-positive-control.sh` を変更したら `make test-profile-dep-graph-positive-control`（偽の内側の検査と実物のリポジトリの回帰テスト）も通す（`make profile-dep-graph-positive-control` も `make deny` が呼ぶ）。`scripts/profile-test-count-check.sh` を変更したら `make test-profile-test-count-check`（合成の入力と偽の cargo の回帰テスト。CI の `verify` ジョブが本体 `make profile-test-count-check` と回帰テストを呼び、`verify-macos` ジョブが本体を呼ぶ）も通す。`make upper-layer-check` と `make test-upper-layer-check` は CI の `deny` ジョブが呼ぶ。`scripts/upper-layer-check.sh` を変更したら `make test-upper-layer-check`（合成の入力と一時 workspace の実物の cargo metadata の回帰テスト）も通す。`scripts/upper-source-check.sh` を変更したら `make test-upper-source-check`（実物の `crates/upper` を写した変異体と合成の入力の回帰テスト。関数ごとの契約の呼び出しと失敗の構築の走査を含む。CI の `deny` ジョブが本体 `make upper-source-check` と合わせて呼ぶ）も通す。`scripts/baseline-positive-control.sh` を変更したら `make test-baseline-positive-control`（偽の検査で定義ごとの判定を、一時 workspace の実物の出力でも確かめる回帰テスト。CI の `deny` ジョブが呼ぶ）も通す。`make baseline-positive-control` は CI の `deny` ジョブが `make deny` の後に呼ぶ。`scripts/public-api-diff.sh` を変更したら `make test-public-api-diff`（合成 JSON の回帰テスト。CI の `test-hooks` ジョブが呼ぶ）も通す。`scripts/rerun-compare.sh` を変更したら `make test-rerun-compare`（合成の記録の部品の回帰テスト。CI の `test-hooks` ジョブが呼ぶ。`crates/core/tests/rerun_round_trip.rs` が枠の書き出しの実物を通す）も通す。`scripts/spirv-repro-check.sh` を変更したら `make test-spirv-repro-check`（偽のコマンドと合成の入力の回帰テスト。CI の `test-hooks` ジョブが呼ぶ）も通す。`measure/` または `scripts/measure-verify.sh` を変更したら `make measure-verify`（測定専用の別 workspace の fmt / clippy / test / 依存の検査。CI の `deny` ジョブが呼ぶ）も通す。`scripts/wasm-node-check.sh`・`wasm/node/` または `wasm/crates/parity-host` を変更したら `make test-wasm-node-check`（偽の node・wasm-bindgen・cargo と合成の結果の回帰テスト。CI の `test-hooks` ジョブが呼ぶ）も通す。`make wasm-node-check` は Node v24.13.0 と wasm-bindgen の CLI が要る実物の実行で、CI の `wasm-arm64` ジョブ（Linux arm64〔ubuntu-24.04-arm〕。Node と wasm-bindgen の CLI を版固定・SHA256 検証で導入し、`make wasm-verify` / `make wasm-size` / `make wasm-node-check` / `make wasm-web-load-check` / `make wasm-bundler-load-check` を流す）が呼ぶ。CI の `verify-macos` ジョブ（標準の `macos-latest`。`backend-metal` を有効にした `make verify` / `make build-profiles` / `make profile-test-count-check` / `make public-api-webgpu-check` / `make measure-verify` / `make baseline-verify` を流す。device の要る試験と `xcrun metal` は流さず、ruleset の必須チェックに登録している。TASK-158 のポインタ）は `make wasm-node-check` を呼ばない。`scripts/wasm-web-load-check.sh` または `wasm/node/load-web.mjs` を変更したら `make test-wasm-web-load-check`（偽の node・cargo・wasm-bindgen と、本物の node で偽の glue を読む回帰テスト。CI の `deny` ジョブが呼ぶ）も通す。`make wasm-web-load-check` は Node v24.13.0 と wasm-bindgen の CLI が要る実物の実行で、CI の `wasm-arm64` ジョブが呼ぶ。`scripts/wasm-bundler-load-check.sh` または `wasm/node/bundler/` を変更したら `make test-wasm-bundler-load-check`（偽の node・cargo・wasm-bindgen と、本物の node で偽の glue を読む回帰テスト。CI の `deny` ジョブが呼ぶ）も通す。`make wasm-bundler-load-check` は Node v24.13.0 と wasm-bindgen の CLI と `wasm/node/bundler` で `npm ci --ignore-scripts` で入れた道具が要る実物の実行で、CI の `wasm-arm64` ジョブが呼ぶ。`scripts/wasm-build-check.sh` を変更したら `make test-wasm-build-check`（合成の入力・偽の cargo と一時 workspace の実物の回帰テスト。CI の `deny` ジョブが呼ぶ）も通す。`scripts/wasm-backend-check.sh` を変更したら `make test-wasm-backend-check`（合成の rustdoc JSON・tree と偽の cargo、一時 workspace の実物と陽性対照の回帰テスト）も通す（CI の `deny` ジョブが本体 `make wasm-backend-check` と回帰テストを呼ぶ）。`scripts/wasm-compile-probe-check.sh` を変更したら `make test-wasm-compile-probe-check`（合成の `build-profiles.sh` と偽の cargo の回帰テスト。CI の `deny` ジョブが呼ぶ）も通す。`make wasm-build-check`（`Makefile` の入口は共通の crate の型の名前を `--require-type` で渡す）は CI の `deny` ジョブが `make wasm-verify` の後に呼ぶ（`--cfg-only` の `cfg:` の行は `make wasm-verify` の中でも流れる）。`scripts/build-profiles.sh` の wasm-abi の 2 版の release ビルドは `verify` ジョブの `make build-profiles` で流れる。`scripts/hooks/` を変更したら `make test-hooks`（CI の `test-hooks` ジョブ）も通す
- **CI**: ジョブを追加したら `ci.yml` の `ci-complete` の `needs` に必ず追加する
- **EditorConfig**: 生成・編集したファイルは editorconfig-checker を通す（pre-commit で staged を検査）。`*.rs` は 4 スペース、staged の `*.rs` は pre-commit で `rustfmt --check`
- **セキュリティレビュー**: PR 作成前に OWASP Top 10・秘密情報・spec 漏えいを確認（[security](.claude/rules/security.md)）
- **ユーザー承認フロー**: implement-issue は計画承認後に実装。依存追加・Issue 起票・スコープ外対応はユーザー承認を経る

## hooks（settings.json）

| イベント | 内容 |
| -------- | ---- |
| SessionStart | 日本語・委譲・Conventional Commits（`--no-verify` 禁止）・spec 機密・依存固定・unsafe 規約・計画承認のリマインダーを表示 |
| PostToolUse（`Edit\|Write`） | 編集した `*.rs` を `rustfmt` で整形（edition は `Cargo.toml` の `[workspace.package]` から取得、無ければ 2024。`jq` / `rustfmt` / 対象ファイルが無ければ何もしない） |

個人設定は `.claude/settings.local.json`（git 管理外）に置く。
