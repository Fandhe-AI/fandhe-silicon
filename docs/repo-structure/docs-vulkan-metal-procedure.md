# リポジトリ構造の詳細: docs/ の一覧（Vulkan（後半）・Metal の実行手順・記録の例・docs/spec）

`CLAUDE.md` の Repository Structure から移したツリーの行（`docs/` 配下の文書。原文のまま）。ツリーを更新するときはここに書く。索引は [repo-structure-details.md](../repo-structure-details.md)。

```text
├── docs/vulkan-capability-query.md  # Vulkan の背後実装の能力の問合せ（TASK-174）の所在と、本リポの現状の事実・能力の表と問合せ（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base a39582f）・今の値の補い（base 23664f95）
├── docs/vulkan-capability-list.md  # Vulkan の背後実装の能力の一覧・形式単位・表示先の鍵・上限（TASK-180）の所在と、本リポの現状の事実・表示先の鍵の行とテクスチャの大きさの上限（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段
├── docs/vulkan-compute-extension-capability.md  # Vulkan の背後実装の compute の拡張の鍵の問合せの値（TASK-2061）の所在と、本リポの現状の事実・鍵ごとの結果・対応するテスト・確かめ方
├── docs/vulkan-address-mode-query.md  # Vulkan の背後実装のアドレスモードの 2 機能の問合せの値（TASK-1196）の所在と、本リポの現状の事実・2 機能の行（1/2）・device の要る試験（1/2）・サンプラーの作成との整合の試験（2/2）・完了の条件の確かめ（2/2）・段
├── docs/vulkan-decision-policies.md  # Vulkan の能力の問合せの結果を決定表と 2 つの利用コードの模擬へ流す試験（TASK-1364）の所在と、本リポの現状の事実・能力の問合せの結果を利用コードの模擬へ流す試験（2/3）・段
├── docs/vulkan-buffer-pool.md  # Vulkan の背後実装のバッファの確保・再利用の一覧・ゼロ化（TASK-327）の所在と、本リポの現状の事実・確保の上限・確保・ゼロ化・再利用の一覧（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base fc164b7）・今の値の補い（base 420345fa）・今の値の補い（メモリ型の選び）
├── docs/vulkan-allocate-limit.md  # Vulkan の背後実装の確保の上限と模擬の OOM の後の継続の試験（TASK-328）の所在と、本リポの現状の事実・上限の確保の device の要る試験（1/3）・模擬の OOM の後の継続の device の要る試験（2/3）・完了の条件の確かめ（3/3）・段
├── docs/vulkan-upload-download.md  # Vulkan の背後実装の upload・download_blocking の範囲とあふれの検査（TASK-329）の所在と、本リポの現状の事実・境界の入力の試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base fc164b7）・`download_blocking` の待ち
├── docs/vulkan-download-async.md  # Vulkan の download_async（TASK-331）の所在・呼び出しの時点・配達の点・待つ間の拒否と取り消し・破棄・確かめ方
├── docs/vulkan-handle-check.md  # Vulkan の背後実装のハンドルの検証と free の無視（TASK-330）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base fc164b7）
├── docs/vulkan-simulated-device-lost.md  # Vulkan の背後実装の模擬のロスト（TASK-2933）の所在と、本リポの現状の事実・世代の読み方（1/4）・模擬のロスト（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 3ae802a）・今の値の補い（base 8da468ea）
├── docs/vulkan-device-lost.md  # Vulkan の背後実装の模擬のロストの後の操作の拒否と作り直し（TASK-187）の所在と、本リポの現状の事実・ロストの後の操作の拒否（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段・今の値の補い（base 8da468ea）・今の値の補い（base 420345fa）・既存の試験との照合（TASK-335 の 1/4）・ロストの後の free の遅延解放の試験（TASK-335 の 2/4）・今の値の補い（base 07f7f2f9）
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
├── docs/vulkan-sampler-create.md  # Vulkan の背後実装のサンプラーの作成（TASK-404）の所在と、本リポの現状の事実・作成で照らす順と返す値（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 0970f0ec）
├── docs/vulkan-create-pipeline.md  # Vulkan の背後実装の compute の口と compute パイプラインの生成の門（TASK-790）の所在と、照らす順と返す値・問合せの値・試験
├── docs/vulkan-create-pipeline-checked.md  # Vulkan の `create_pipeline_checked` の引数の宣言の照らし（TASK-447）の所在と動き・試験・完了の条件の確かめ（4/4）
├── docs/vulkan-render-pipeline.md  # Vulkan の背後実装の描画パイプラインの生成の照らし（TASK-871）の所在と、照らす順と返す値・門の表の語の列・作る物と状態・下位の失敗・試験・完了の条件の確かめ（5/6）
├── docs/vulkan-dispatch-record.md  # Vulkan の背後実装の dispatch の記録の照らし・投入の計画・記述子セットの管理（TASK-791）の所在と、照らす順と返す値・試験・パイプラインの出どころの印（TASK-2969 の 1/9）・開いた記録先どうしで 1 つのパイプラインを使う試験（TASK-444）
├── docs/vulkan-dispatch-ranges.md  # Vulkan の背後実装の dispatch が触る範囲の照らし（TASK-2797）の所在と、本リポの現状の事実・返る値・行を足すときの条件・対応するテスト
├── docs/vulkan-query-set.md  # Vulkan の背後実装の問合せの組（TASK-616）の所在と、本リポの現状の事実・作成で照らす順と返す値・タイムスタンプの書き込みと投入の動き・問合せの結果の解決と確かめていない解決先の拒否・device の要る試験（4/5）・完了の条件の確かめ（5/5）
├── docs/vulkan-render-encoder.md  # Vulkan の背後実装の描画の記録先の作成（TASK-872）の所在と、照らす順と返す値・作る記録先・記録先の破棄・使う操作・device に触らない試験・device の要る試験・完了の条件の確かめ（6/6）・描画の記録と完了の条件の確かめ（TASK-873）
├── docs/vulkan-render-draw-slots.md  # Vulkan の背後実装の描画の slots の照らし（TASK-450）の関数・文と順・呼ぶ場所・単体試験・device の要る試験
├── docs/vulkan-render-submit.md  # Vulkan の背後実装の描画の投入（TASK-874）の所在と、`submit_render` の照らす順と返す値・描画先の手放し・記述子セットの使い回し・完了の条件の確かめ
├── docs/vulkan-target-copy.md  # Vulkan の背後実装の描画先からバッファへの写し（TASK-603）の所在と、本リポの現状の事実・照らす順・投入の時の動き・描画先の中身・device の要る試験・完了の条件の確かめ
├── docs/vulkan-texture-format-query.md  # Vulkan の背後実装のテクスチャの形式の鍵の値（TASK-1322）の所在と、本リポの現状の事実・捕捉と 8 ビット系 15 行の値・8 ビット系 15 鍵の問合せと作成の device の要る試験（4/6）・完了の条件の確かめ（6/6）
├── docs/vulkan-texture-format-query-16-32-bit.md  # 16 ビット系 15 形式の行（TASK-1323 の 1/4）・16 ビット系 15 鍵の値の試験（TASK-1323 の 2/4）・完了の条件の確かめ（TASK-1323 の 4/4）・32 ビット系・詰め形式 13 形式の行（TASK-1324 の 2/6）・32 ビット系・詰め形式 13 鍵の値の device に触らない試験（TASK-1324 の 3/6）・32 ビット系・詰め形式 13 鍵の問合せと作成の device の要る試験（TASK-1324 の 4/6）・完了の条件の確かめ（TASK-1324 の 6/6）
├── docs/vulkan-texture-format-query-compressed.md  # BC 系 14 形式の行と機能の有効化（TASK-1326 の 1/4）・BC 系 14 鍵の値の試験（TASK-1326 の 2/4）・完了の条件の確かめ（BC 系）・ETC2・EAC 10 形式と ASTC の LDR 28 鍵の行と機能の有効化（TASK-1327 の 2/6）・ASTC の Hdr 14 鍵の行と機能の有効化（TASK-1327 の 3/6）・ETC2・EAC・ASTC の値の試験（TASK-1327 の 4/6）・完了の条件の確かめ（ETC2・EAC・ASTC）
├── docs/vulkan-texture-format-query-wide-planar.md  # `R64Uint` の行と機能の有効化（TASK-1325 の 2/6）・`NV12`・`P010` の行と機能の有効化（TASK-1325 の 3/6）・`R64Uint`・`NV12`・`P010` の値の試験（TASK-1325 の 4/6）・完了の条件の確かめ（TASK-1325 の 6/6）
├── docs/vulkan-texture-format-query-depth-stencil.md  # 深度・ステンシル 5 形式の行と形式の選び（TASK-1328 の 2/6）・選んだ形式でのテクスチャの作成（TASK-1328 の 3/6）・深度・ステンシルの問合せと作成の試験（TASK-1328 の 4/6）・完了の条件の確かめ（TASK-1328 の 6/6）
├── docs/vulkan-texture-create.md  # Vulkan の背後実装のテクスチャの作成（TASK-400）の所在と、本リポの現状の事実・テクスチャの作成と作成の鍵（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・描画先の用途とマルチサンプルの 3 つの鍵
├── docs/vulkan-texture-copy-spec.md  # Vulkan の背後実装のコピーの指定の写し（TASK-403）の所在と、本リポの現状の事実・写しの関数と試験（1/4）・device の表を引く照らし（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/vulkan-texture-destroy.md  # Vulkan の背後実装のテクスチャの破棄（TASK-402）の所在と、本リポの現状の事実・テクスチャの破棄と device の要る試験（1/4）・受け付けない handle の破棄と識別子の再利用の device の要る試験（2/4）・描画先の破棄のロストの後の device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/vulkan-shader-arith.md  # Vulkan の背後実装の f16・16bit storage・float の atomic の加算の有効化（TASK-942）の所在と、本リポの現状の事実・feature と有効にする機能の選び方（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/vulkan-offscreen-target-formats.md  # Vulkan の背後実装の `Bgra8Unorm`・`Rgba32Float` の描画先の作成の試験（TASK-395）の所在と、本リポの現状の事実・`Bgra8Unorm` の描画先の作成の試験（2/4）・`Rgba32Float` の描画先の作成の試験と公開の口の 2 形式の試験（3/4）・確かめ方・段
├── docs/vulkan-dispatch-checked.md  # Vulkan の背後実装の `dispatch_checked` の宣言の照らしと `dispatch_ex` の呼び出しの数の試験（TASK-449）の所在と、本リポの現状の事実・`dispatch_ex` を数える包みと device に触る陽性対照の試験（1/4）・容量不足の束縛の C4 と上限を超える宣言の C8 の device の要る試験（2/4）・存在しない BufferHandle を束縛した M=0 の拒否と C5〜C8 のあふれの device の要る試験（3/4）・完了の条件の確かめ（4/4）・組を作る操作と使う操作の試験（補い 1/1）
├── docs/vulkan-flow-kernels.md  # Vulkan の 2 つのフローの試験（TASK-507）と、試験だけのカーネル 3 つのソース・変換のコマンド・道具の版・SHA-256
├── docs/vulkan-graphics-device.md  # Vulkan の背後実装の描画の device の要件（TASK-870）の所在と、本リポの現状の事実・要件を照らす関数の入力と返す値・差し込みの入口・試験・完了の条件の確かめ（4/4）
├── docs/vulkan-apple-build.md  # macOS 向けのビルドに Vulkan の背後実装がどう含まれるかと、macOS 向けの lint の組（TASK-1514）
├── docs/gl-adapter.md  # GL の背後実装の adapter の列挙（TASK-2596）・版の読み方（TASK-2603）・情報の読み方（TASK-2604）・sRGB のクリアの判定（TASK-2608）・debug の関数の選び方（TASK-2610）の所在と、模擬の部品で確かめた動き・完了の条件の確かめ（TASK-2596 の 4/4・TASK-2603 の 6/6・TASK-2604 の 6/6・TASK-2609 の 6/6）
├── docs/gl-backend-skeleton.md  # GL の背後実装の骨格（TASK-2583）の feature・モジュール・target ごとの子と、型検査と `unsafe` の個数の試験の所在
├── docs/gl-device.md  # GL の背後実装の context の順番と、device を開く処理・片付け（TASK-2607）・sRGB のクリアのプログラム（TASK-2608）・名前を送るかの門（TASK-2610）・GL の関数の読み込み（TASK-2599）の所在と、模擬で確かめた動き・完了の条件の確かめ（TASK-2607 の 4/4・TASK-2610 の 4/4・TASK-2608 の 4/4）
├── docs/gl-submit.md  # GL の背後実装の投入と完了の確かめ・待ち・使用中のバッファの解放（TASK-2694）の所在と、模擬で確かめた動き・完了の条件の確かめ（TASK-2694 の 6/6）
├── docs/gl-buffer-transfer.md  # GL の背後実装のバッファの 0 クリアとコピー（TASK-2680）の所在と、模擬で確かめた動き・完了の条件の確かめ
├── docs/gl-buffer-to-texture.md  # GL の背後実装のバッファからテクスチャへのコピー（TASK-2681）の所在と、模擬で確かめた動き・完了の条件の確かめ
├── docs/gl-egl-context.md  # GL の背後実装の EGL の context の作成（TASK-2599）の所在と動き・完了の条件の確かめ
├── docs/gl-egl-context-lifetime.md  # GL の背後実装の EGL の context の sRGB の有効化・debug のメッセージ・順番・破棄の、完了の条件の確かめ（TASK-2600）
├── docs/gl-pipeline-input.md  # GL の背後実装が受けるパイプラインの入力の種類の照らし（TASK-2656）・計算のシェーダーの変換とコンパイル（TASK-2657）・計算のパイプラインを作る内側の関数（TASK-2664）の所在と動き・TASK-2656 と TASK-2657 の完了の条件の確かめ
├── docs/gl-egl-setup.md  # GL の背後実装の EGL の display の用意（TASK-2598）の所在と動き・完了の条件の確かめ（TASK-2598 の 8/8）
├── docs/gl-command-encoder.md  # GL の背後実装の記録先と命令の列（TASK-2686）の所在と、模擬で確かめた動き・完了の条件の確かめ
├── docs/gl-fence.md  # GL の背後実装の fence（TASK-2692）と待ち（TASK-2693）の所在と、模擬で確かめた動き・完了の条件の確かめ
├── docs/gl-texture-create.md  # GL の背後実装がテクスチャの記述子から target と確保の方式を選び、device の内側で確保して破棄する関数（TASK-2649・2650）の所在と、返す値・完了の条件の確かめ、GL の形式の対応表（TASK-2650）
├── docs/gl-wgl-context.md  # GL の背後実装の WGL の context の作成（TASK-2601）の所在と、模擬で確かめた動き・完了の条件の確かめ
├── docs/gl-query-set.md  # GL の背後実装の問合せの組の target の選び方・作成と破棄・命令の記録と実行・解決（TASK-2695・TASK-2696）の所在と、模擬で確かめた動き・完了の条件の確かめ
├── docs/gl-simulation-completion.md  # GL の背後実装の模擬（TASK-2587）の完了の条件の確かめ
├── docs/gl-transition.md  # GL の背後実装の用途の遷移と `glMemoryBarrier`（TASK-2685）の所在と、模擬で確かめた動き・完了の条件の確かめ
├── docs/gl-sampler-create.md  # GL の背後実装のサンプラーの値の写し・作成と破棄（TASK-2653。完了の条件の確かめを含む）の所在と、模擬で確かめた動き
├── docs/gl-bind-group.md  # GL の背後実装の束縛の組（TASK-2655）の所在と、模擬で確かめた動き
├── docs/gl-binding-slots.md  # GL の背後実装の束縛の配置と slot の割り当て（TASK-2654）の所在と、返す値・完了の条件の確かめ
├── docs/gl-texture-view.md  # GL の背後実装のテクスチャの view の作成と破棄（TASK-2652）の所在と、模擬で確かめた動き
├── docs/gl-buffer-create.md  # GL の背後実装のバッファの確保の呼び方の選び・GL の呼び出し・確保と解放（TASK-2646）・CPU 側のメモリと読み戻し（TASK-2647）の所在と、模擬で確かめた動き・完了の条件の確かめ（TASK-2646 の 5/5・TASK-2647 の 6/6）
├── docs/gl-buffer-map.md  # GL の背後実装のバッファの対応付けの所在と、対応付けられるバッファ・待ちと通知・ビューの貸し出しの模擬で確かめた動き（TASK-2648）・完了の条件の確かめ
├── docs/metal-run-procedure.md  # Metal の実機での試験の実行手順と、手順のスクリプト（metal-session.sh）の振る舞い・回帰テストとの対応（TASK-19）
├── docs/publish-check.md     # crate を公開する前に流す照合（`scripts/publish-check.sh`）の所在・出す中身と公開する側の文書を照らす（`text`）・tag と `.crate` を照らす（`tag`）・公開 API の抽出を残し、版の間で比べる（`api-record`・`api-diff`）・公開の前に流す順・振る舞いとテストの対応・確かめ方（TASK-1519）
├── docs/session-record.example.json  # 回ごとの記録のダミーの記入例（session-record-check の回帰テストが合格を確かめる）
├── docs/run-record.example.json  # run ごとの記録のダミーの記入例（書き出しの実物とバイト一致。perf-record-check の回帰テストが合格を確かめる）
├── docs/repo-structure-details.md  # リポジトリ構造の詳細（`CLAUDE.md` の Repository Structure から移したツリーの詳細。原文のまま）と `docs/` の一覧の索引
├── docs/repo-structure/      # リポジトリ構造の詳細: `docs/` の一覧（`CLAUDE.md` の Repository Structure から移したツリーの行。原文のまま）
├── docs/rules/               # `.claude/rules/contract-shaping-escalation.md` から移した細目（原文のまま）
├── docs/claude-md-details.md  # `CLAUDE.md` から原文のまま移した詳細
├── docs/spec/                # private submodule（明示取得が必要）
```
