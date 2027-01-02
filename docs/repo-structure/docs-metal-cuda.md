# リポジトリ構造の詳細: docs/ の一覧（Metal（後半）・CUDA（前半））

`CLAUDE.md` の Repository Structure から移したツリーの行（`docs/` 配下の文書。原文のまま）。ツリーを更新するときはここに書く。索引は [repo-structure-details.md](../repo-structure-details.md)。

```text
├── docs/metal-pvrtc-create-check.md  # Metal の device で PVRTC の形式のテクスチャの作成を試みる試験の所在と、本リポの現状の事実・試験の振る舞い・確かめ（2/2）（TASK-1380）
├── docs/metal-memory-thresholds.md  # Metal の背後実装のメモリの予算の閾値（TASK-1397）の所在と、本リポの現状の事実と確かめ方（1/6）・資源の作成の閾値（2/6）・喪失の閾値（3/6）・作成の閾値の device の要る試験（4/6）・喪失の閾値の device の要る試験（5/6）
├── docs/metal-offscreen-target.md  # Metal の背後実装の描画先の作成（TASK-377）の所在と、本リポの現状の事実・描画先の作成と描画の口（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 1f797625）・今の値の補い（base 78b65718）
├── docs/metal-offscreen-target-formats.md  # Metal の背後実装の `Bgra8Unorm`・`Rgba32Float` の描画先の作成の試験（TASK-380）の所在と、本リポの現状の事実・`Bgra8Unorm`・`Rgba32Float` の描画先の作成の試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-offscreen-sizes.md  # Metal の背後実装の `Rgba8Unorm` の描画先の大きさの作成の試験（TASK-381）の所在と、本リポの現状の事実・試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-offscreen-checks.md  # Metal の背後実装の描画先の作成の入力の検査と失敗の値（TASK-382）の所在と、本リポの現状の事実・入力の検査と失敗の値（1/6〜3/6）・device の要る試験（4/6）・4 GiB の 1 枚の試験（5/6）
├── docs/metal-offscreen-lost.md  # Metal の背後実装の模擬のロストの後の描画先の作成の試験（TASK-383）の所在と、本リポの現状の事実・模擬のロストの後の描画先の作成の device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-render-pipeline.md  # Metal の背後実装の描画のパイプラインの作成（TASK-842）の所在と、本リポの現状の事実・描画のパイプラインの作成（1/6〜3/6）・device の要る試験（4/6・5/6）・段の表・完了の条件の確かめ（6/6）
├── docs/metal-color-format.md  # Metal の描画パイプラインの色の形式の指定（TASK-849）の試験の入力・試験の名前・流し方
├── docs/metal-render-input-check.md  # Metal の描画パイプラインの生成の失敗の返りの確かめの所在と、本リポの現状の事実・中身の整った入力の拒否（1/2）・描画パイプラインの状態の生成の失敗の返り（1/2）・確かめ方・完了の条件の確かめ（2/2）（TASK-850）
├── docs/metal-render-encoder.md  # Metal の背後実装の描画の記録先（TASK-843）の所在と、本リポの現状の事実・描画先の表の項目と照らす部品・`create_render_encoder` の記録先の作成・`create_render_encoder_with_depth` の記録先の作成・device の要る試験（4/4）
├── docs/metal-render-draw.md  # Metal の背後実装の描画の記録（TASK-844）の所在と、本リポの現状の事実・照らす順と値の検査の部品（1/6）・`draw_ex` の記録（2/6）・`draw` の記録（3/6）・device の要る試験（4/6）・公開の口だけから呼ぶ契約テスト（5/6）・完了の条件の確かめ（6/6）
├── docs/metal-render-draw-slots.md  # Metal の背後実装の描画の slots の照らし（TASK-432）の部品（1/4）・描画の記録への接続（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/metal-render-submit.md  # Metal の背後実装の描画の投入（TASK-845）の所在と、本リポの現状の事実・照らす順と拒む値・試験の一覧と件数・確かめ（4/4）
├── docs/metal-target-copy.md  # Metal の背後実装の描画先からバッファへの写し（TASK-597）の所在と、本リポの現状の事実・照らす順・投入の時の動き・確かめ方
├── docs/metal-foreign-target.md  # Metal の別の device の描画先の拒否（TASK-384）の所在と、本リポの現状の事実・記録先の作成の拒否（1/3）
├── docs/metal-render-timestamp.md  # Metal の背後実装の描画パスのタイムスタンプの書き込みの照らす部品（TASK-865）の所在と、本リポの現状の事実・照らす順・確かめ方
├── docs/metal-render-fixed-state.md  # Metal の背後実装の描画パスの固定機能の状態（TASK-858）の所在と、本リポの現状の事実・ビューポートとシザー矩形の値の検査（1/4）・4 つの設定の操作の照らす順と Metal への設定（2/4）・device の要る試験（3/4）
├── docs/metal-capability-query.md  # Metal の背後実装の能力の問合せ（TASK-173）の所在と、本リポの現状の事実・能力の表と問合せ（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base c5c2151）・今の値の補い（base ebafd36d）・今の値の補い（base ac9dec9b）・今の値の補い（base f43f41b6）・今の値の補い（base c11c5493）・今の値の補い（base 03ae1ba9）・今の値の補い（base e0c2a0a8）・今の値の補い（base ec8c26b2）・今の値の補い（TASK-1824）
├── docs/metal-family-answer.md  # Metal の背後実装の GPU family の問いの答えと能力の表の値（TASK-185）の所在と、本リポの現状の事実・問いの答えと能力の表の値（1/3）・答えを差し替えた device の試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base ebafd36d）・今の値の補い（base ec8c26b2）
├── docs/metal-capability-probe.md  # Metal の背後実装の能力の問合せの probe（TASK-182）の所在と、本リポの現状の事実・登録の表と S3 を返す規則（1/4）・request の中の probe と接続（2/4）・device の試験（3/4）・完了の条件の確かめ（4/4）
├── docs/metal-capability-ledger.md  # Metal の背後実装の能力の問合せの実装台帳（TASK-147）の所在と、本リポの現状の事実・台帳の表と S4 を返す規則（1/3）・query・query_ex への接続と device の試験（2/3）・完了の条件の確かめ（3/3）
├── docs/metal-vulkan-only-feature-query.md  # Metal の背後実装の Vulkan 専用の 4 機能の問合せの値（TASK-1226）の所在と、本リポの現状の事実・Vulkan 専用の 4 機能の行（2/4）・device の要る試験（3/4）・今の値の補い（base ac9dec9b）・完了の条件の確かめ（4/4）・今の値の補い（base f43f41b6）・今の値の補い（base c11c5493）
├── docs/metal-raster-feature-query.md  # Metal の背後実装のポリゴンの点の塗り・保守的ラスタライズの問合せの値の試験（TASK-1190）の所在と、本リポの現状の事実・2 機能の行（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段
├── docs/metal-polygon-line-query.md  # Metal の背後実装のポリゴンの線描きの問合せの値（TASK-1189）の所在と、本リポの現状の事実・行（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段
├── docs/metal-shader-misc-feature-query.md  # Metal の背後実装の早い深度の試験・重心座標・頂点ごとの値の 3 機能の問合せの値（TASK-1166）の所在と、本リポの現状の事実・行（2/8〜4/8）・試験・段
├── docs/metal-texture-atomic.md  # Metal の背後実装のテクスチャの atomic の能力の行と作成（TASK-1951）
├── docs/metal-poll-lost.md  # Metal の背後実装の模擬のロストの後の `poll`・`poll_ex` の試験（TASK-593）の所在と、本リポの現状の事実・模擬のロストの後の `poll`・`poll_ex` の device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-capability-insufficient.md  # Metal の背後実装の能力不足の模擬と能力の要求の照らし（TASK-176）の所在と、本リポの現状の事実・能力不足の模擬の device の要る試験（1/6）・compute のパイプラインの生成（2/6）・dispatch の当て直し（3/6）・描画のパイプラインの生成（4/6）・公開の口からの実の不足（5/6）・完了の条件の確かめ（6/6）
├── docs/metal-compute-extension-capability.md  # Metal の背後実装の compute の拡張の鍵の問合せの値（TASK-2051）の所在と、本リポの現状の事実・鍵ごとの結果・対応するテスト・確かめ方・完了の条件の確かめ
├── docs/metal-sync-combination.md  # Metal の背後実装の同期の組の問合せ（TASK-2047）の所在と、本リポの現状の事実・32 組の値・試験・流し方
├── docs/metal-error-values.md  # Metal の背後実装の能力の取得の失敗と確認済みの非対応の区別・診断・能力不足の照らす順（TASK-556）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/foreign-submit-token.md  # 別 device の `SubmitToken` の試験（TASK-353）の所在と本リポの現状・Metal の試験（1/6）・Vulkan の試験（2/6）・CUDA の試験（4/6）・完了の条件の確かめ（5/6）
├── docs/foreign-submit-token-results.md  # 別 device の `SubmitToken` の Metal・Vulkan・CUDA の結果と戻り値の型、その完了の条件の確かめ（TASK-2937・TASK-2938・TASK-2939）
├── docs/metal-device-drop.md  # Metal の背後実装の device の破棄（TASK-189）の所在と、本リポの現状の事実・`Drop` の待ちと記録先の破棄（1/4）・明示の破棄（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 075fb6da）・今の値の補い（TASK-189 の追加）
├── docs/metal-allocate-sizes.md  # Metal の背後実装の確保と往復の大きさの試験（TASK-314）の所在と、本リポの現状の事実・確保と往復の大きさの試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-allocate-limit.md  # Metal の背後実装の確保の上限と模擬の OOM の後の継続の試験（TASK-315）の所在と、本リポの現状の事実・上限の確保の device の要る試験（1/3）・模擬の OOM の後の継続の device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/metal-gpu-timing-lost.md  # Metal の背後実装の模擬のロストの後の `gpu_timing` の試験（TASK-596）の所在と、本リポの現状の事実・模擬のロストの後の `gpu_timing` の device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-gpu-timing-dispatch.md  # Metal の背後実装の `dispatch_ex` を含む投入の `gpu_timing` の試験（TASK-596）の所在と、本リポの現状の事実・`dispatch_ex` を含む投入の `gpu_timing` の device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/metal-upload-download.md  # Metal の背後実装の `upload`・`download_*` の用途の検査（TASK-316）の所在と、本リポの現状の事実・`upload`・`download_*` の用途の検査（1/3）・用途の検査の device の要る試験（2/3）・完了の条件の確かめ（3/3）・用途で拒むときの下位の API の呼び出し・今の値の補い（base 420345fa）
├── docs/metal-buffer-copy-clear.md  # バッファのコピーとクリアの記録の操作と Metal の背後実装（TASK-610）の所在と、本リポの現状の事実・記録の操作の口（1/4）・Metal の記録と投入（2/4）・device の要る試験（3/4）・用途で拒むときの下位の API の呼び出し・完了の条件の確かめ（4/4）・今の値の補い（base 925c4f7）・今の値の補い（base 5b71dda）・今の値の補い（base fc164b7）・今の値の補い（base 420345fa）
├── docs/metal-buffer-destroy.md  # バッファの明示の破棄 `MemoryOps::destroy` と Metal の背後実装（TASK-324）の所在・試験の名前・完了の条件の確かめ
├── docs/metal-multi-queue.md    # Metal の追加の queue の順序・queue をまたぐ照らしと待ち（TASK-326）
├── docs/metal-cache-key-fields.md  # Metal のキャッシュキーの function constant の値と版の欄の試験（TASK-502）の所在と、本リポの現状の事実・キャッシュキーの function constant の値と版の欄の試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-device-identifiers.md  # Metal の device の registry_entry_id と fingerprint の所在・振る舞い・試験（TASK-1417）
├── docs/metal-metallib-repro.md  # Metal の metallib の作成の再現の試験（TASK-498）の所在・部品と直列の試験（1/4）・並行の試験（2/4）
├── docs/metal-device-lost.md  # Metal の背後実装の模擬のロストの後の操作の拒否と作り直し（TASK-186）の所在と、本リポの現状の事実・ロストの後の操作の拒否（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base c1cf679）・今の値の補い（base 3ae802a0）・今の値の補い（base 78b65718）・ロストの後の解放の保留の回収（TASK-322）・門で止めた投入と完了の callback を残した明示の破棄（TASK-281）・完了の条件の確かめ（TASK-281 の 3/4）・今の値の補い（TASK-189 の追加）
├── docs/metal-on-complete.md  # Metal の背後実装の完了の通知と検証の報告の受け口（TASK-595）の所在と、本リポの現状の事実・検証の報告の受け口の登録（1/3）・ロストの後の on_complete の device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/metal-download-async.md  # Metal の背後実装の `download_async`（TASK-318）の所在と、本リポの現状の事実・登録して戻る値とその場で呼ぶ値・配達の点・待ちの間の拒否と取り消し・破棄と `Drop` の値・試験の対応・確かめ方・段・完了の条件の確かめ（7/7）
├── docs/metal-runtime-error.md  # Metal の背後実装の `simulate_runtime_error`（TASK-280）の所在と、本リポの現状の事実・device の要る試験（2/3）・完了の条件の確かめ（3/3）・回収の前後の値と失敗の記録（TASK-562）・失敗にした投入の `gpu_timing`（TASK-596）・完了の条件の確かめ（TASK-562 の 2/2）
├── docs/metal-error-scope.md  # Metal の device でのエラーの範囲の試験（TASK-1451）の所在と、本リポの現状の事実・試験（2/4）・完了の条件の確かめ（4/4）
├── docs/metal-recovery-record.md  # Metal の回復の可否の試験と試験の対応（TASK-282）の所在・場面ごとの試験の表・確かめ方・完了の条件の確かめ（TASK-282 の 5/6）
├── docs/metal-fault-gate.md  # Metal の背後実装の試験用の門と遅延解放の試験（TASK-319）の所在と、本リポの現状の事実・門の仕込みと開け（1/4）・device の要る試験（2/4）・遅延解放の device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 6e269d6b）
├── docs/metal-release-backlog.md  # Metal の背後実装の解放の保留の数・件数の上限・回収の点（TASK-320）の所在と、本リポの現状の事実・解放の保留の数（1/3）・件数の上限・上限を超える負荷・回収の点の device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/metal-submission-state.md  # Metal の背後実装の投入状態と資源の寿命（TASK-321）の所在と、本リポの現状の事実・device の要る試験
├── docs/metal-wait-blocking.md  # Metal の背後実装の `wait_blocking`（TASK-594）の所在と、本リポの現状の事実・待つ前の照らしと返す値（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段・今の値の補い（base 3ae802a0）・device 全体の確かめと待ち（TASK-1890）
├── docs/metal-completion-failures.md  # Metal の背後実装の完了不明の模擬（TASK-279）の所在と、本リポの現状の事実・device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-device-loss-detection.md  # Metal の背後実装の実際のデバイスロストの検出（TASK-192）の所在と、本リポの現状の事実・検出の判定と移し（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・段
├── docs/metal-lost-pipeline.md  # Metal の背後実装のロストの後のパイプラインの生成とロストの理由（TASK-557）の所在と、本リポの現状の事実・ロストの後のパイプラインの生成と device の要る試験（1/2）・完了の条件の確かめ（2/2）
├── docs/metal-texture-create.md  # Metal の背後実装のテクスチャの作成と問い合わせ（TASK-385）の所在と、本リポの現状の事実・テクスチャの作成と作成の鍵（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）・Apple の family の無い device の作成の鍵（4/4）・16 ビット正規化 6 形式の作成と提供する形式の集合（TASK-1316 の 1/4）・BC 14 形式の作成と BC の性質の捕捉（TASK-1319 の 1/4）・ETC2・EAC 10 形式と ASTC 42 通りの作成（TASK-1320 の 1/4）・`Depth32FloatStencil8` の作成と depth-stencil 5 形式の写し（TASK-1321 の 1/4）・描画先の用途とマルチサンプルの 3 つの鍵（TASK-1951）
├── docs/metal-texture-destroy.md  # Metal の背後実装の描画先の破棄（TASK-387）の所在と、本リポの現状の事実・描画先の破棄の試験（1/5）・受け付けない handle の破棄の試験（2/5）・色と深度の組の破棄と識別子の払い出しの試験（3/5）・テクスチャの破棄の試験（4/5）・完了の条件の確かめ（5/5）
├── docs/metal-texture-copy-spec.md  # Metal の背後実装のコピーの指定の写し（TASK-388）の所在と、本リポの現状の事実・コピーの指定の写し（1/4）・device の表を引く照らし（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/metal-texture-format-query.md  # Metal の背後実装の形式の鍵の問合せの値（TASK-1315）の所在と、本リポの現状の事実・段・主題ごとの頁への索引
├── docs/metal-texture-format-query-8bit.md  # 8 ビット系 15 形式の鍵の表（1/4）・15 鍵の値の device に触らない試験（2/4）・15 鍵の問合せと作成の device の要る試験（3/4）・完了の条件の確かめ（4/4）
├── docs/metal-texture-format-query-32bit-packed.md  # 32 ビット系・詰め形式 13 形式の鍵の表・値の device に触らない試験・問合せと作成の device の要る試験・完了の条件の確かめ（TASK-1317）
├── docs/metal-texture-format-query-16bit.md  # 16 ビット系 15 形式の鍵の表・値の device に触らない試験・問合せと作成の device の要る試験・完了の条件の確かめ（TASK-1316）
├── docs/metal-texture-format-query-bc.md  # BC 14 形式の鍵の表・値の device に触らない試験・問合せと作成の device の要る試験・完了の条件の確かめ（TASK-1319）
├── docs/metal-texture-format-query-etc2-eac-astc.md  # ETC2・EAC 10 形式と ASTC 42 組の鍵の表・値の device に触らない試験・問合せと作成の device の要る試験・完了の条件の確かめ（TASK-1320）
├── docs/metal-texture-format-query-depth-stencil.md  # depth-stencil 5 形式の鍵の表・値の device に触らない試験・問合せと作成の device の要る試験・完了の条件の確かめ（TASK-1321）
├── docs/metal-query-set.md  # Metal の背後実装の問合せの組の作成・破棄・周期（TASK-609）の所在と、本リポの現状の事実・動き・作らない形・確かめ方・タイムスタンプの書き込みと投入での標本（3/6）・問合せの結果の解決と確かめていない解決先の拒否（4/6）・device の要る試験（5/6）・完了の条件の確かめ（6/6）
├── docs/cuda-device-request.md  # CUDA の背後実装の device の取得・診断・確保（TASK-160）の所在と、本リポの現状の事実・request の検査（1/5）・device の取得・診断・確保（2/5）・初期化の失敗の差し込み（3/5）・device の要る試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 1f31a93）
├── docs/cuda-device-ownership.md  # CUDA の背後実装の device の所有形態の所在と、`Shared` の共有・`Imported` の context の取り込み（TASK-172）
├── docs/cuda-request-no-fallback.md  # CUDA の背後実装の request の組み合わせの検査と、ほかの背後実装の provider を呼ばないことの試験（TASK-290）の所在と、本リポの現状の事実・組み合わせの検査の試験（1/3）・ほかの背後実装の provider を呼ばないことの試験（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-command-submit.md  # CUDA の背後実装の投入（TASK-604）の所在と、本リポの現状の事実・記録先の集合と submit（1/5）・投入の完了の問い合わせ（2/5）・複数の記録先の一括投入（3/5）・投入の device の要る試験（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 5b71dda）・今の値の補い（base 90b8b4e）・今の値の補い（base 25769d1）・今の値の補い（base 931ba492）・request で得た device の dispatch を含む投入の device の要る試験（6/7）・完了の条件の確かめ（7/7）・今の値の補い（TASK-191 の追加）・記録先を後で別のスレッドから投入する試験（TASK-628）
├── docs/cuda-create-pipeline.md  # CUDA の背後実装のパイプラインの生成（TASK-803）の所在と、本リポの現状の事実・入力の分類と配置の検査（1/4）・NVRTC のコンパイルとパイプラインの表（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 85bc0dbc）・今の値の補い（base bfd3834b）・今の値の補い（base 931ba492）・今の値の補い（base afd723c）・今の値の補い（base 26cd5acc）
├── docs/cuda-buffer-pool.md  # CUDA の背後実装のバッファの再利用の一覧とゼロ化（TASK-340）の所在と、本リポの現状の事実・再利用の一覧とゼロ化（1/4）・境界の入力の試験（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 5b71dda）・今の値の補い（base 90b8b4e）・今の値の補い（base 931ba492）・今の値の補い（base 67dfc423）
├── docs/cuda-allocate-limit.md  # CUDA の背後実装の確保の上限と模擬の OOM の後の継続の試験（TASK-341）の所在と、本リポの現状の事実・上限の確保の device の要る試験（2/6・3/6）・模擬の OOM の後の継続の device の要る試験（4/6・5/6）・段・完了の条件の確かめ（1/6）
├── docs/cuda-capability-query.md  # CUDA の背後実装の能力の問合せ（TASK-175）の所在と、本リポの現状の事実・能力の表と問合せ（1/4）・能力の表の共通の規則の検査（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 2de25555）・今の値の補い（base 1f797625）・今の値の補い（base 1dcd7241）・今の値の補い（base 70e0edd8）・今の値の補い（base 0619894）・今の値の補い（base 743844ce）・今の値の補い（base ef3fa140）・今の値の補い（TASK-1826）
├── docs/cuda-residency.md  # CUDA の背後実装の常駐の操作（TASK-1826）の所在と、本リポの現状の事実・操作の返す値・問合せの返す値・試験・確かめ（2/2）
├── docs/cuda-capability-probe.md  # CUDA の背後実装の能力の問合せの probe（TASK-184）の所在と、本リポの現状の事実・登録の表と S3 を返す規則（1/4）・request の中の probe と接続（2/4）・device の試験（3/4）・完了の条件の確かめ
├── docs/cuda-capability-list.md  # CUDA の背後実装の能力の一覧・形式単位・表示先の鍵・上限（TASK-181）の所在と、本リポの現状の事実・能力の一覧・形式単位・表示先の鍵の試験（1/3）・device の要る試験（2/3）・完了の条件の確かめ（3/3）
├── docs/cuda-decision-policies.md  # CUDA の能力の問合せの結果を決定表と 2 つの利用コードの模擬へ流す試験（TASK-1365）の所在と、本リポの現状の事実・能力の問合せの結果を利用コードの模擬へ流す試験（2/3）・段
├── docs/cuda-ext-accessors.md  # CUDA の背後実装の拡張アクセサ（TASK-197）の所在と、本リポの現状の事実・物理 GPU の識別子（1/4）・相互運用と故障の差し込みの口（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 788d89a）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 283f144）・今の値の補い（base 6e269d6）・成果物の検査の口（5/5）・段（5/5）・今の値の補い（base e56c74a）・今の値の補い（base 2ff141a）
├── docs/cuda-import-semaphore-timeline.md  # CUDA の背後実装の timeline semaphore の取り込みの照らし（TASK-727）の所在と、本リポの現状の事実・ハンドルの照らしと試験（1/2）・完了の条件の確かめ（2/2）
├── docs/cuda-simulated-device-lost.md  # CUDA の背後実装の模擬のロスト（TASK-2934）の所在と、本リポの現状の事実・世代の読み方と `free` の照合（1/4）・模擬のロスト（2/4）・device の要る試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 1417dc5）・今の値の補い（base 70ab958）・今の値の補い（base 283f144）・今の値の補い（base 931ba492）
```
