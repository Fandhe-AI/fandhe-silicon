# リポジトリ構造の詳細: docs/ の一覧（cpu-ops・試験の枠・測定・Metal（前半））

`CLAUDE.md` の Repository Structure から移したツリーの行（`docs/` 配下の文書。原文のまま）。ツリーを更新するときはここに書く。索引は [repo-structure-details.md](../repo-structure-details.md)。

```text
├── docs/cpu-ops-surface-check.md  # 契約の crate の `cpu_ops` の公開の型と feature の有無の確かめの所在・feature `cpu-ops` を外した構成のコンパイル失敗の試験（1/4）・`contract-core` だけの組（2/4）・公開の型と trait の形の試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 25d8dc2）・今の値の補い（base 0f8b01c）・今の値の補い（base ed82c18）・今の値の補い（base 2f35b9e）（TASK-2457）
├── docs/cpu-ops-elementwise-check.md  # 要素ごとの演算の出力の全要素が書かれることの試験の所在・出力の全要素が書かれることの試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 25d8dc2）・今の値の補い（base 42731d8）・今の値の補い（base 0f8b01c）・今の値の補い（base 2f35b9e）（TASK-2455）
├── docs/cpu-ops-elementwise-special.md  # 要素ごとの演算の NaN・±Inf・±0 の確かめの所在・NaN・±Inf・±0 の入力を当てる試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base fbbd70d）・今の値の補い（base 2f35b9e）（TASK-2456）
├── docs/cpu-ops-gemm-scalar-rules.md  # 行列積の scalar 版の積和の順と特殊値の確かめの所在・積和の順と特殊値の入力の試験（1/2）・完了の条件の確かめ（2/2）（TASK-2445）
├── docs/cpu-ops-gemm-wasm-rules.md  # wasm32 の行列積の和の順の確かめの所在・語ごとのビットで比べる参照の種類（1/3）・和の順の参照と 9 行（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 8a43647a）（TASK-2447）
├── docs/cpu-ops-gemm-neon-rules.md  # 行列積の aarch64 の neon 版の和の順と k の端数の確かめの所在・和の順と k の端数の試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 8a43647a）（TASK-2446）
├── docs/cpu-ops-gemm-special.md  # 行列積の simd 版に NaN・±Inf・±0 の入力を当てる確かめの所在・NaN・±Inf・±0 の入力を当てる試験（1/2）・完了の条件の確かめ（2/2）（TASK-2448）
├── docs/cpu-ops-gemm-zero-dims.md  # 行列積の m・k・n に 0 を含む入力の確かめの所在・0 を含む入力の試験（1/4）・Node での照合の種類（2/4）・0 次元のケースと行（3/4）・完了の条件の確かめ（4/4）（TASK-2449）
├── docs/cpu-ops-length-mismatch.md  # 行列積と要素ごとの演算の長さの合わない入力の確かめの所在・長さの合わない入力の試験（4/6）・Node での行（5/6）・完了の条件の確かめ（6/6）（TASK-2460）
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
├── docs/exec-small-matmul.md  # 下-2 の小さな行列積の列の型・2 つの入口・長さの拒否・経路の選び方の所在（TASK-2171）・試験用の口で Native を外す指定（TASK-2173）
├── docs/parity-small-matmul-inputs.md  # 小さな行列積の試験の入力と CPU の参照の所在（TASK-2172）
├── docs/public-api-wgpu-check.md  # 公開 API に wgpu の型が無いことの検査の所在・振る舞い・対応するテスト・確かめ方（TASK-10）
├── docs/public-api-contract-check.md  # 契約の crate の実物に当てた公開 API の検査の確かめの所在と、本リポの現状の事実・本番の feature の組と --all-features での wgpu 系の参照（1/4）・外部 crate の一覧とチップの SDK の型（2/4）・公開 API の検査の実行の記録（3/4）・外部 crate の一覧（4/4）・完了の条件の確かめ（4/4）・段の表・本リポでの反映の方針（TASK-253）
├── docs/compute-public-api-check.md  # compute の公開の型に当てた公開 API の検査の所在・対象の型と所在・検査ごとの走査の範囲・観測の記録・確かめ方（TASK-770）・今の値の補い（base 1fbb0c81）
├── docs/public-api-webgpu-check.md  # 公開 API の検査（TASK-241）の所在と、本リポの現状の事実・現状と前提の確認（1/6）・(1) の検査の実装（2/6）・(1) の検査の試験（3/6）・(2) の検査の実装と試験（4/6）・(3) の検査の実装と試験（5/6）・CI への組み込みと完了の条件の確かめ（6/6）・名前に WebGPU の語を含む公開の操作・型（TASK-155）・現状と前提の確認（1/4）・SubmitToken を受ける公開の口の検査の実装（2/4）・SubmitToken を受ける口の検査の試験（3/4）・未投入の印の試験（4/4）・完了の条件の確かめ（4/4）（TASK-313）・macOS の組でも流す（TASK-155 の 4/5）
├── docs/dep-graph-wgpu-check.md  # 依存グラフの wgpu 系 crate の検査の所在・出力の読み方・数え方の定義の所在と変える手順・確かめ方（TASK-11）
├── docs/profile-dep-graph-check.md  # 依存グラフのプロファイルごとの検査（CpuOnly・ComputeOnly の Metal の組と per-header feature）の所在・出力の読み方・数え方の定義の所在・陽性対照（一覧に 1 件足すと落ちることの確かめ）・確かめ方・完了の条件の確かめ（5/6）・プロファイルごとの件数の記録（6/6）（TASK-228）・現状と前提の確認（1/6）（TASK-229）・Graphics（Vulkan）の組の検査（2/6）・Graphics と相互運用の組の検査（3/6）・選んでいない SDK と比較基準の差の検査（4/6）・試験（5/6）・完了の条件の確かめと件数・差の記録（6/6）・今の値の補い（base 3e32680）（TASK-229）
├── docs/public-api-diff.md   # 公開 API の差分の道具の所在・2 つの JSON の作り方・流し方・振る舞いと対応するテスト・確かめ方・完了の条件の確かめ（5/5）（TASK-17）・シグネチャまで比べる（TASK-1519）
├── docs/measurement-record.md  # 測定の記録の形式と置き場の決定の記録の所在と、本リポの現状の事実・本リポでの反映の方針（TASK-28）・本体の種類と検出の結果の記録（TASK-1088）
├── docs/measurement-tool.md  # 性能を測る共通の道具の所在・本リポの現状の事実・形の設計（決定の記録のポインタと守る規約）・現状の形（3/8〜7/8・9/11・10/11）・完了の条件の確かめ（8/8）（TASK-27）・本リポでの反映の方針
├── docs/measurement-tool-current-values.md  # 性能を測る共通の道具の今の値と、足した部品（TASK-27。`docs/measurement-tool.md` から分けた頁）: 回の run_ids との突き合わせ（TASK-2947）・CPU の演算の時間を測る bin（TASK-2960）・依存の承認の件数の現状・今の値の補い（base 3e32680・d082bc1・55fd9c1・2847d3c・592f8f19・c7a1954c）・probe の JSON から環境の断面を作る部品（TASK-2950）
├── docs/perf-gate-rule.md  # 性能の値を採る前の門の規則の所在と、本リポの現状の事実・段の表・門の規則（2/4）・試験（3/4）・完了の条件の確かめ（4/4）・本リポでの反映の方針（TASK-1026）
├── docs/perf-variation-rule.md  # 性能の判定の変動の幅の規則の所在と、本リポの現状の事実・形の設計（決定の記録のポインタと守る規約）・変動の幅の規則（3/6）・測り直しと判定不能の扱い（4/6）・再現の試験（5/6）・段の表・完了の条件の確かめ（6/6）・本リポでの反映の方針（TASK-1027）
├── docs/gemm-perf.md  # 行列積の性能の run の 1 セルの枠の所在・環境変数・検査の順・計画と参照・子の起動・門の結果の照らし・記録・集計・g1・g2 の入口・g5・g7 の入口・確かめ方（TASK-1065）
├── docs/gemm-perf-session.md  # 行列積の性能の回の流れ（副命令 `run`）と所要時間の見積もり（`estimate`）の引数・止まる理由・出すファイル・試験（TASK-1065）
├── docs/detection-counting.md  # 変異体の検出の結果を数える道具の所在と、本リポの現状の事実・段の表・変異体ごとの分類（1/4）・下限・上限とセルのラベル（2/4）・コマンドと境界の入力の試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 1b5ab17）・今の値の補い（base 55fd9c1）（TASK-1082）
├── docs/detection-aggregation.md  # 無害な変異体の検出の結果を数える道具の所在と、本リポの現状の事実・段の表・無害な変異体ごとの分類（1/6）・偽陽性率の下限・上限とラベル（2/6）・経路ごとの合算と全経路で未達の読み（3/6）・成功基準の集約と報告の書式（4/6）・集約を出すコマンドと境界の入力の試験（5/6）・完了の条件の確かめ（6/6）（TASK-1083）
├── docs/detection-manifest.md  # 変異体の一覧（TASK-1085）の所在と、本リポの現状の事実・一覧の型と JSON の書き出し・読み込み（1/6）・凍結の記録と一覧の SHA-256（2/6）・凍結の後の改変の検出（3/6）・件数と内訳・審査の記録・対象外の記録の検査（4/6）・検査のコマンドと合成の記入例と境界の入力の試験（5/6）・完了の条件の確かめ（6/6）
├── docs/detection-review.md   # 審査の確認の記録（TASK-1086）の所在と、本リポの現状の事実・審査の確認の記録の型と JSON の書き出し・読み込み（1/4）・4 種類・割り当ての内側・打ち切りの秒数・推測の記録の検査（2/4）・検査のコマンドと合成の記入例と見本の変異体の試験（3/4）・完了の条件の確かめ（4/4）
├── docs/detection-order.md    # 順序の記録（TASK-1087）の所在と、本リポの現状の事実・順序の記録の型と JSON の書き出し・読み込み（1/6）・順序の検査（2/6）・作業の場の記録・規則の型と見てはいけない物の混入の検査（3/6）・検査のコマンドと合成の記入例（4/6）・順序の逆転・混入・作り直しの見本と境界の入力の試験（5/6）・完了の条件の確かめ（6/6）
├── docs/detection-means-table.md  # 検出手段の一覧表（TASK-1084）の所在と、本リポの現状の事実・一覧表の型と 1 行の JSON（1/4）・測定ごとの台帳と適用範囲の読み出し（2/4）・期待との照らしとコマンドと境界の入力の試験（3/4）・完了の条件の確かめ（4/4）
├── docs/detection-d1.md  # 変異体の作業ツリーで cargo test を流す実行器（TASK-1090）の所在と、本リポの現状の事実・段の表・プロセスの監督（1/5）・試験の出力の読み取りと陽性の判定（2/5）・ビルドと試験の実行器と型で拒否の扱い（3/5）・判定を 1 行で出すコマンドと見本の変異体の試験（4/5）・完了の条件の確かめ（5/5）
├── docs/clock-resolution.md  # 時刻の分解能の測定（TASK-2950）の所在と、本リポの現状の事実・CPU の時計の分解能（1/4）・GPU の時計の分解能と記録・完了の条件の確かめ（4/4）
├── docs/metal-device-request.md  # Metal の背後実装の device の取得・診断・確保の所在・振る舞い・確かめ方（TASK-158）
├── docs/metal-device-request-tests.md  # 同上の対応するテスト
├── docs/metal-device-request-supplements.md  # 同上の今の値の補い・dispatch の拒否の試験・完了の条件の確かめ
├── docs/metal-device-ownership.md  # Metal の背後実装の device の所有形態の所在と、`Imported` の取り込みと拒否（1/6）、`Shared` の共有（2/6）、`Imported` の device の要る試験（3/6）・`Shared` の device の要る試験（4/6）・背後実装の外から中身を読まないことの検査の試験（5/6）・完了の条件の確かめ（6/6）（TASK-170）
├── docs/metal-device-descriptor.md  # Metal の device の作成・再利用・要求の照らしの今の姿（TASK-1423）
├── docs/metal-request-no-fallback.md  # Metal の背後実装の request の組み合わせの検査と失敗の伝播の試験（TASK-277）の所在と、本リポの現状の事実・組み合わせの検査と失敗の伝播の試験（1/2）・完了の条件の確かめ（2/2）・provider の request の呼び出しの数（3/5）・ほかの背後実装の provider の呼び出しが 0 回であることの試験（4/5）・完了の条件の確かめ（5/5）
├── docs/metal-profile-returns.md  # Metal の背後実装の `CpuOnly` の要求と鍵の一覧の外の機能 ID の返し（TASK-167）の所在と、本リポの現状の事実・`CpuOnly` の拒否と一覧の外の機能 ID（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/metal-compile-options.md  # Metal の `create_pipeline` のコンパイルのオプション（TASK-774）の所在と、本リポの現状の事実・オプション付きの入力の生成（1/3）・device の要る生成の試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base da4f3d1）・投入と CPU の参照との比べ・既定の `Msl` の比べ（TASK-487）・完了の条件の確かめ（TASK-487 の 2/2）
├── docs/metal-error-mapping.md  # Metal の背後実装の作成・提供しない操作のエラーの写し方（TASK-278）の所在と、本リポの現状の事実・device の要る試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/metal-unsupported-input.md  # Metal の対応しない入力の拒否の確かめ（TASK-244）の所在と、本リポの現状の事実・中身の整った入力の拒否（1/2）・確かめ方・完了の条件の確かめ（2/2）・`create_pipeline_checked` の拒否（TASK-488）・完了の条件の確かめ（TASK-488 の 2/2）
├── docs/metal-ext-accessors.md  # Metal の背後実装の拡張アクセサ（TASK-195）の所在と、本リポの現状の事実・4 つのアクセサの返り・device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-artifact-failure-check.md  # Metal の背後実装の MSL のコンパイルの失敗と無い入口名の返し（TASK-489）の所在と、本リポの現状の事実・compute の入口ごとの返しの試験と結果の名前の部品（1/3）・パイプライン状態の作成が失敗しうる入力の候補の試験と出力の行の形（2/3）・完了の条件の確かめ（3/3）
├── docs/metal-pipeline-reflection.md  # Metal のパイプラインの reflection の取り出し（TASK-493）の所在と、本リポの現状の事実・値の型と対応表（1/4）・reflection の取り出し（2/4）・device の要る試験（2/4・3/4）・完了の条件の確かめ（4/4）・段の表・今の値の補い（base 3cd4a0c）
├── docs/metal-artifact-hooks.md  # Metal の成果物の検査の口（`artifact-inspection` の裏の `ArtifactHooks`）の所在と、本リポの現状の事実・共通の crate の口（1/8）・パスとファイルの部品（2/8）・Metal の上書き（3/8）・device の要る試験（3/8〜7/8）・完了の条件の確かめ（8/8）・段の表（TASK-492）・宣言つきで archive から作る口（TASK-497 の 1/6）
├── docs/metal-dispatch-record.md  # Metal の dispatch の記録（TASK-775）の所在と、本リポの現状の事実・記録の前の検査（1/5）・最後に使った投入と解放の保留（2/5）・記録と積み（3/5）・device の要る試験（4/5）・完了の条件の確かめ（5/5）・段の表・今の値の補い（base f433877）・今の値の補い（base 2847d3c）・今の値の補い（base 075fb6da）・今の値の補い（base 36d319c8）・今の値の補い（base 420345fa）・今の値の補い（base e75dc932）・パイプラインの出どころの印（TASK-2968 の 1/10）・WGSL から作ったパイプラインの照らし（TASK-496 の 3/5）
├── docs/metal-dispatch-record-path.md  # Metal の dispatch の記録と投入の経路（TASK-67）・バッファの表の錠を取る回数（1/5）・引数の照らしの使い捨ての列（2/5）・投入で記録を写さない（3/5）・番号で引く表のハッシュ（4/5）・完了の条件の確かめ（5/5）
├── docs/metal-dispatch-checked.md  # Metal の投入の前の検査の上書き（TASK-436）の所在と、本リポの現状の事実・上書きの振る舞い（1/5）・宣言の照らしの関数の試験（2/5）・device の要る試験（3/5・4/5）・完了の条件の確かめ（5/5）・段の表・今の値の補い（base 2847d3c）
├── docs/metal-checked-bindings.md  # Metal の `check_bindings`・`dispatch_prechecked` の上書きの動き・試験・確かめ方（TASK-437）
├── docs/dispatch-operand-gemm-zero.md  # GEMM の 2 番目の次元が 0 の宣言を C8 で拒む試験の一覧・確かめ方（TASK-477）
├── docs/metal-create-pipeline-checked.md  # Metal の背後実装の宣言とカーネル引数を突き合わせてからのパイプラインの生成（TASK-435）の所在と、本リポの現状の事実・2 つの入口の順・比べ・device に触らない試験・device の要る試験・完了の条件の確かめ（5/5）・コンパイルの数えと dtype の対応の全組の試験（TASK-570 の 1/4）・`MslWithOptions` の入力での C2 の試験（TASK-570 の 2/4）・完了の条件の確かめ（TASK-570 の 3/4）
├── docs/metal-wgsl-input.md  # Metal の背後実装の WGSL の入力（TASK-496）の所在と現状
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
├── docs/metal-metallib-input.md  # Metal の metallib のバイト列から compute パイプラインを作る入力（TASK-1680）の所在・口ごとの扱い・動き・一時ファイル・試験
├── docs/metal-archive-repro.md  # Metal の binary archive の書き出しの再現の試験（TASK-497）の所在・部品と直列の試験（2/6）・4 プロセス同時 5 ラウンドの並行の試験（3/6）・差の位置の行とスレッド並列の試験（4/6）・既定の数学モードの観察（5/6）・出力の一致で判定する形（7/7）
```
