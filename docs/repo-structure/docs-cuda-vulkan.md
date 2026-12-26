# リポジトリ構造の詳細: docs/ の一覧（CUDA（後半）・Vulkan）

`CLAUDE.md` の Repository Structure から移したツリーの行（`docs/` 配下の文書。原文のまま）。ツリーを更新するときはここに書く。索引は [repo-structure-details.md](../repo-structure-details.md)。

```text
├── docs/cuda-copy-clear.md  # CUDA の背後実装のバッファのコピーとクリアの記録（TASK-624）の所在と、本リポの現状の事実・記録と投入と解放の保留（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 25769d1）・今の値の補い（base b1acf99）
├── docs/cuda-query-set.md  # CUDA の背後実装の問合せの組（TASK-623）の所在と、本リポの現状の事実・作成・破棄・種類・個数・周期と基準の event（1/6）・タイムスタンプの書き込みの記録と投入での積み込み（2/6）・問合せの結果の解決と確かめていない解決先の拒否（3/6）・`gpu_timing` の event の時刻（4/6）・device の要る試験（5/6）・完了の条件の確かめ（6/6）
├── docs/cuda-gpu-timing.md  # CUDA の背後実装の `gpu_timing` の返しを device で照らす試験（TASK-608）の所在と、本リポの現状の事実・試験と対応の頁（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-completion-failures.md  # CUDA の背後実装の完了不明の模擬（TASK-292）の所在と、本リポの現状の事実・device の要る試験（2/8・3/8）・実装の側の rustdoc（5/8）
├── docs/cuda-wait-blocking.md  # CUDA の背後実装の `wait_blocking`（TASK-606）の所在と、本リポの現状の事実・待つ前の照らしと待ちの部品（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・完了を確かめられなかった投入のバッファの保留（4/5）・完了の条件の確かめ（5/5）
├── docs/cuda-download-async.md  # CUDA の背後実装の `download_async`（TASK-344）の所在と、本リポの現状の事実・呼び出しの時点の値・駆動の点・待ちの間の拒否と取り消し・破棄と `Drop` の値・試験・完了の条件の確かめ
├── docs/cuda-poll.md  # CUDA の背後実装の `poll`・`poll_ex`（TASK-605）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-release-backlog.md  # CUDA の背後実装の解放の保留の数・ゼロ化の完了待ち・回収の点（TASK-346）の所在と、本リポの現状の事実・device の要る試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・門で止めた投入の device の要る試験（4/4）
├── docs/cuda-buffer-destroy.md  # CUDA の背後実装のバッファの明示の破棄の内部の入口（TASK-350）の所在と、本リポの現状の事実・手放しの行き先と次の一歩・破棄したバッファの扱いの device の要る試験（2/4）・使用中のバッファの破棄と `free` との違いの device の要る試験（3/4）・完了の条件の確かめ（4/4）・共通の口を通す試験
├── docs/cuda-zeroing-observation.md  # CUDA のゼロ化の完了待ちの数を読む試験（TASK-563）の所在と、本リポの現状の事実・所在・数える量・数える点・出力の行・device に触らない試験・device の要る試験・event に終わったかを聞く試験・確かめ方
├── docs/cuda-handle-check.md  # CUDA の背後実装のハンドルの検証と `free` の無視（TASK-343）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-create-pipeline-ptx.md  # CUDA の背後実装の PTX の入力のパイプラインの生成（TASK-804）の所在と、本リポの現状の事実・PTX の入力の受け付けと NVRTC の呼び出し口（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 3dd568de）
├── docs/cuda-lost-release.md  # CUDA の背後実装の模擬のロストの後の解放の保留と回収（TASK-348）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2）・device の要る試験の強め（3/4）・完了の条件の確かめ（4/4）・3/4 の経過の照らしの点の補い
├── docs/cuda-error-mapping.md  # CUDA の背後実装のエラーの写し方（TASK-291）の所在と、本リポの現状の事実・受け付けない入力の理由と失敗の写し（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base f3990c4c）・今の値の補い（base 931ba492）・今の値の補い（base 80037e6b）
├── docs/cuda-error-values.md  # CUDA の背後実装の能力の取得の失敗と確認済みの非対応の区別（TASK-560）の所在と、本リポの現状の事実・device の要る試験（3/4）・段
├── docs/cuda-dispatch-record.md  # CUDA の背後実装の dispatch の記録と投入（TASK-805）の所在と、本リポの現状の事実・記録の時点の照らしと投入の門（1/4）・カーネルの起動と仮引数の照らし（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base e57d795）・パイプラインの出どころの印（TASK-2970 の 1/8）
├── docs/cuda-dispatch-check.md  # CUDA の背後実装の dispatch の記録時の照らし（TASK-806）の所在と、本リポの現状の事実・dispatch_dims の 0 と上限の照らし（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base e57d795）
├── docs/cuda-dispatch-usage.md  # CUDA の dispatch の束縛の用途の検査（TASK-1812）の所在と、本リポの現状の事実・束縛の用途の照らし（1/4）・段・用途の申告と申告のない操作の拒否の device の要る試験（2/4）・`UNIFORM` を申告したバッファをカーネルの引数で渡す device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/cuda-dispatch-handle-check.md  # CUDA の背後実装の dispatch に渡すハンドルの拒否の試験（TASK-456）の所在と、本リポの現状の事実・現状と前提の確認（1/4）・device の要る試験（2/4・3/4）・完了の条件の確かめ（4/4）・段
├── docs/cuda-compute-rejections.md  # CUDA の背後実装のロスト・能力不足・取り違えの後の compute の操作の試験の対応（TASK-814）の所在・試験と入力の対応・確かめ方・完了の条件の確かめ（2/2）
├── docs/cuda-device-lost.md  # CUDA の背後実装の模擬のロストの後の操作の拒否と作り直し（TASK-188）の所在と、本リポの現状の事実・ロストの後の操作の拒否（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・device の要る試験の強め（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 931ba492）
├── docs/cuda-lost-pipeline.md  # CUDA の背後実装の模擬のロストの後のパイプラインの生成とロストの理由（TASK-561）の所在と、本リポの現状の事実・ロストの後のパイプラインの生成と device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-sticky-error.md  # CUDA の背後実装の sticky error を受けたときのロストへの移し（TASK-194）の所在と、本リポの現状の事実・sticky error の判定とロストへの移し（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-sticky-buffer.md  # CUDA の背後実装の sticky error の差し込みの後のバッファの操作の試験の対応（TASK-564）の所在と、本リポの現状の事実・試験と入力の対応・完了の条件の確かめ（3/3）
├── docs/cuda-recovery.md  # CUDA の背後実装の誤りの後・ロストの後・実行時エラーの後の継続（TASK-294）の所在と、本リポの現状の事実・device の要る試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-driver-minimum.md  # CUDA の背後実装が device を作る driver の版の下限の所在と、本リポの現状の事実・版の下限の確かめ（2/6）・device の要る試験（4/6）・完了の条件の確かめ（6/6）（TASK-1497）
├── docs/cuda-removed-api-check.md  # CUDA Toolkit で無くなる名前がソースに無いことと、古い compute capability の問合せの値の確かめの所在・無くなる名前が無いことの試験（2/4）・古い compute capability の問合せの値（3/4）・完了の条件の確かめ（4/4）（TASK-1498）
├── docs/cuda-capability-insufficient.md  # CUDA の背後実装の能力不足の模擬（TASK-178）の所在と、本リポの現状の事実・能力不足の模擬の device の要る試験（1/2）・完了の条件の確かめ（2/2）・パイプラインの生成の能力の要求の照らし（3/5）・dispatch の記録の当て直し（4/5）・完了の条件の確かめ（5/5）・段（3/5〜5/5）・今の値の補い（base 7cb3d6eb）・device が持たない機能を使う入力の生成（6/7）・完了の条件の確かめ（7/7）・段（6/7・7/7）
├── docs/cuda-capability-insufficient-checks.md  # CUDA の背後実装の能力不足の模擬（TASK-178）の完了の条件の確かめ（5/5）の記録
├── docs/cuda-ptx-run.md  # CUDA の背後実装の `Ptx` の入力のパイプラインの投入（TASK-524）の所在と、本リポの現状の事実・`Ptx` の入力のパイプラインの投入の device の要る試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 82eda4fd）
├── docs/cuda-coopmat-gemm.md  # CUDA の協調行列の GEMM の試験（TASK-88）の所在と、本リポの現状の事実・入力と参照（1/5）・確かめ方
├── docs/cuda-ptx-signed-zero-run.md  # CUDA の `Ptx` の経路の -0.0 の追加入力（TASK-981）の所在と本リポの現状・試験（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-submission-state.md  # CUDA の背後実装の投入状態と資源の寿命（TASK-347）の所在と、本リポの現状の事実・投入状態と資源の寿命の device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-cudac-flow.md  # CUDA の背後実装の `CudaC` の入力のフローの投入（TASK-525）の所在と、本リポの現状の事実・`CudaC` の入力のフローの device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-native-kernels.md  # CUDA の N のカーネル 4 入口と投入（TASK-952）の所在・入口と束縛・動き・確かめ方・G のカーネル 4 入口（2/4）・出力の形の試験（3/4）・完了の条件の確かめ（4/4）・照らした結果（8 入口）
├── docs/native-function.md  # 作ったパイプラインの中身を利用者に見せる口（TASK-542）の所在と動き・背後実装によらない部品（2/4）
├── docs/cuda-native-ptx-search.md  # CUDA の N・G の 8 入口の PTX の検索の対応表と期待の判定（TASK-956）の所在・対応表・判定・結果の行・試験（2/4）・NVRTC が出した PTX を検索する device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/cuda-cudac-options.md  # CUDA の背後実装のオプション付きの CUDA C（TASK-526）の所在と、本リポの現状の事実・渡す列・キー・拒否の値・試験・確かめ方・段
├── docs/cuda-cudac-defines.md  # CUDA C の入力の定数の定義（TASK-1679）の所在と、本リポの現状の事実・渡す列・値の字句・拒否の値・試験・確かめ方・段
├── docs/cuda-wgsl-input.md  # CUDA の背後実装の WGSL の入力（TASK-537）の所在と本リポの現状・段の順と失敗の値・仮引数の約束と投入の照らし・診断・試験の一覧と件数・確かめ方・確かめ（4/4）・段
├── docs/cuda-fandhe-ai-kernels.md  # CUDA の文字列リテラルのカーネルの取り出しと実行の試験（TASK-527）の所在・外から渡す入力・取り出しと照らし・試験・出力の行・確かめ方・段
├── docs/cuda-multi-dispatch-submit.md  # CUDA で同じカーネルを N 回記録して 1 回で投入する試験（TASK-639）の所在と、本リポの現状の事実・CUDA C のカーネルと CPU の参照（1/4）・N=1 と N=8 の device の要る試験（2/4）・N を増やす device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/cuda-lost-reason.md  # CUDA の背後実装の明示の破棄と模擬のロストの通知の理由（TASK-293）の所在と、本リポの現状の事実・通知の理由の device の要る試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（TASK-191 の追加）
├── docs/cuda-pipeline-cache-key.md  # CUDA の背後実装のパイプラインのキャッシュキー（TASK-538）の所在と、本リポの現状の事実・版の問合せの保持とキーの組み立て（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・`Ptx` の `options_hash`（4/4）
├── docs/cuda-kernel-params.md  # CUDA の背後実装のカーネルの仮引数の位置と大きさの取り出し（TASK-532）の所在と、本リポの現状の事実・仮引数の位置と大きさの取り出し（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-ptx-reproduce.md  # CUDA の背後実装の PTX の再現の測定（TASK-536）の所在と、本リポの現状の事実・NVRTC を直接呼ぶ経路の再現の試験（1/2）・契約の `CudaC` の経路の試験（2/2）
├── docs/cuda-vulkan-external-memory-query.md  # CUDA の背後実装の Vulkan 専用の外部メモリの機能の問合せの値（TASK-1227）の所在と、本リポの現状の事実・外部メモリの 3 機能の行（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 1f797625）・表示の時刻の行・今の値の補い（base 1dcd7241）・今の値の補い（base ef3fa140）
├── docs/cuda-raster-blend-feature-query.md  # CUDA の背後実装のラスタライズ・ブレンドの 5 機能の問合せの値（TASK-1193）の所在と、本リポの現状の事実・5 機能の行（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-shader-misc-feature-query.md  # CUDA の背後実装の shader-misc の 6 機能の問合せの値（TASK-1170）の所在と、本リポの現状の事実・6 機能の行（1/6〜3/6）・device に触らない試験・volatile のカーネルを実行する device の要る試験（4/6）・6 機能の問合せの値を device で読む試験（5/6）・完了の条件の確かめ（6/6）・今の値の補い（`FEATURE_MEMORY_DECORATION_COHERENT` の行・7/7）
├── docs/cuda-subgroup-feature-query.md  # CUDA の背後実装の subgroup の 3 機能の問合せの値（TASK-1135）の所在と、本リポの現状の事実・3 機能の行（1/6〜2/6）・device に触らない試験・warp 組み込み関数のカーネルを実行する device の要る試験（4/6）・3 機能の問合せの値を device で読む試験（5/6）・完了の条件の確かめ（6/6）
├── docs/cuda-vendor-table-query.md  # CUDA の背後実装の資料を根拠にする能力の値（TASK-146）の所在と、本リポの現状の事実・資料を根拠にする行（3/6）・device に触らない試験（5/6）
├── docs/cuda-surface-query.md  # CUDA の背後実装の表示先の鍵の非対応の返し（TASK-203）の所在と本リポの現状・表示先の鍵の値と試験（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-texture-attachment-query.md  # CUDA の背後実装の描画先のテクスチャの 3 つの鍵の値（TASK-1979）の所在と本リポの現状・3 つの鍵の値と試験（1/2）・確かめ（2/2）
├── docs/metal-broken-artifact.md  # 壊した binary archive・metallib の読み込みの観察（TASK-500）の所在と、本リポの現状の事実・壊し方・行の書式・`Reading` の純粋な部品（1/4）・binary archive の device の要る試験（2/4）・metallib の device の要る試験（3/4）
├── docs/metal-cache-check.md  # Metal の成果物キャッシュの照らしの試験（TASK-503）の所在と、本リポの現状の事実・試験の枠と device に触らない部品（1/8）・archive の破損の拒否と作り直し（2/8）・archive のキーの 3 欄の書き換えの拒否と作り直し（3/8）・数学モードの変更の拒否と取り違えの無さ（4/8）・options_hash から数学モードを落とした組み立ての対照（5/8）・metallib の経路（6/8）・完了の条件の確かめ（7/8）
├── docs/cuda-cache-check.md  # CUDA の背後実装の成果物キャッシュの照合（TASK-539）の所在と、本リポの現状の事実・成果物キャッシュの照合の device の要る試験（1/2）・完了の条件の確かめ（2/2）・driver の compute cache と能力の問合せ（TASK-540）
├── docs/cuda-dispatch-extents.md  # CUDA の背後実装の dispatch の `offset` と定数の合計の照らし（TASK-454）の所在と、本リポの現状の事実・`offset` と定数の合計の照らし（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-empty-constant-offset.md  # CUDA の `dispatch_ex` の空の定数と `offset` の拒否の試験の対応（TASK-813）の所在と、本リポの現状の事実・試験と入力の対応（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-texture-create.md  # CUDA の背後実装のテクスチャの作成（TASK-409）の所在と、本リポの現状の事実・テクスチャの作成と破棄と作成の鍵（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-dispatch-checked.md  # CUDA の背後実装の `dispatch_checked` の宣言の照らしと `dispatch_ex` の呼び出しの数の試験（TASK-533）の所在と、本リポの現状の事実・`dispatch_ex` を数える包みと GEMM の M=0 の宣言の試験（1/2）・C5・C6・C7・C8 のあふれの違反の試験（2/2）
├── docs/cuda-dispatch-operand-check.md  # CUDA の背後実装の dispatch の宣言の照らしの device の要る試験（TASK-459）の所在と、本リポの現状の事実・容量不足の C4 と上限の C8 の試験（1/3）・存在しないハンドルを束縛した M=0 と C5〜C8 のあふれの試験（2/3）・完了の条件の確かめ（3/3）・組を作る操作と使う操作の試験（補い 1/1）
├── docs/cuda-checked-entry-record.md  # CUDA の `create_pipeline_checked`・`create_pipeline_checked_with_requirements`・`dispatch_checked` の入口の入力と試験の対応（TASK-812）の所在・入口ごとの入力と試験の対応（4/6）・完了の条件の確かめ（6/6）
├── docs/cuda-entry-precheck.md  # CUDA の背後実装の入口名の事前検査（TASK-530）の所在と、本リポの現状の事実・判定の規則・拒否の値・試験・失敗の入力ごとの値の device の要る試験（3/4）・完了の条件の確かめ（4/4）・段
├── docs/cuda-error-scope.md  # CUDA の device でのエラーの範囲の試験（TASK-1453）の所在と、本リポの現状の事実・試験（2/4）・完了の条件の確かめ（4/4）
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
├── docs/vulkan-wait-blocking.md  # Vulkan の背後実装の `wait_blocking`（TASK-600）の所在と、本リポの現状の事実・待つ前の照らしと待ちの部品（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段・今の値の補い（base 8da468ea）・device 全体の確かめと待ち（TASK-1891）
├── docs/vulkan-copy-clear.md  # Vulkan の背後実装のバッファのコピーとクリアの記録（TASK-618）の所在と、本リポの現状の事実・記録と投入と解放の保留（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段
├── docs/vulkan-device-loss-detection.md  # Vulkan の背後実装の実際のデバイスロストの検出（TASK-193）の所在と、本リポの現状の事実・検出の判定と移し（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段
├── docs/vulkan-release-backlog.md  # Vulkan の背後実装の解放の保留の数・投入済みの表の件数・回収の点（TASK-333）の所在と、本リポの現状の事実・device の要る試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段・門で止めた投入の device の要る試験（4/4）
├── docs/vulkan-buffer-destroy.md  # Vulkan の背後実装のバッファの明示の破棄（TASK-337）の所在と、本リポの現状の事実・内部の入口と手放しの行き先（1/4）・破棄したバッファの扱いの device の要る試験（2/4）・使用中のバッファの破棄と `free` との違いの device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/vulkan-submission-state.md  # Vulkan の背後実装の投入状態と資源の寿命（TASK-334）の所在と、本リポの現状の事実・投入状態の試験の枠と Timeout の後の保留（1/6）・門を開けた後の Complete と回収（2/6）・poll_ex の間の保全（3/6）・submit しない記録先の破棄（4/6）・完了の条件の確かめ（6/6）・段
├── docs/vulkan-offscreen-target.md  # Vulkan の背後実装の描画先の作成（TASK-393）の所在と、本リポの現状の事実・描画先の作成と破棄（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段
├── docs/vulkan-offscreen-sizes.md  # Vulkan の背後実装の `Rgba8Unorm` の描画先の大きさの作成の試験（TASK-396）の所在と、本リポの現状の事実・試験（1/2）・確かめ方・完了の条件の確かめ（2/2）
├── docs/vulkan-offscreen-checks.md  # Vulkan の背後実装の描画先の作成の入力の検査と失敗の値の試験（TASK-397）の所在と、本リポの現状の事実・試験（1/4）・試験（2/4）・試験（3/4）・確かめ方・完了の条件の確かめ（4/4）
├── docs/vulkan-offscreen-lost.md  # Vulkan の背後実装の模擬のロストの後の描画先の作成（TASK-398）の所在と、本リポの現状の事実・所在・ロストの後の作成の返す値（1/2）・確かめ方・段・完了の条件の確かめ（2/2）
```
