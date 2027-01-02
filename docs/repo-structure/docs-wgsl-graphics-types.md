# リポジトリ構造の詳細: docs/ の一覧（WGSL・描画と表示先の型と検査）

`CLAUDE.md` の Repository Structure から移したツリーの行（`docs/` 配下の文書。原文のまま）。ツリーを更新するときはここに書く。索引は [repo-structure-details.md](../repo-structure-details.md)。

```text
├── docs/wgsl-syntax.md      # WGSL のソースの解析の所在と、本リポの現状の事実（TASK-1617）・feature と位置の型（2/12）・字句解析（3/12）・宣言・属性・指示（4/12）・型と式（5/12）・文・診断・入口（6/12）・字句解析の入力ごとの試験（7/12）・宣言・属性・指示の受理の試験（8/12）・型・式・文の受理の試験（9/12）・構文の誤りの試験（10/12）・契約の crate の feature 越しの試験（11/12）・完了の条件の確かめ（12/12）・段の表
├── docs/wgsl-builtin-functions.md  # WGSL の受理表の共有の型と `enable` の名前の集合の所在と、本リポの現状の事実（TASK-1624）
├── docs/wgsl-declarations.md  # WGSL の宣言の受理の判定の所在（TASK-1625）
├── docs/wgsl-semantics.md  # WGSL の意味の検査と定数の値と鍵の型の所在（TASK-1618）
├── docs/wgsl-validation.md  # WGSL の検証の所在（TASK-1619）
├── docs/wgsl-entry-point.md  # WGSL の compute の入口点の解決の所在（TASK-1622）
├── docs/wgsl-cuda-c.md  # WGSL の compute の入口点から CUDA C への変換の所在（TASK-1629）
├── docs/wgsl-msl.md  # WGSL の compute の入口点から MSL への変換の所在（TASK-1627）
├── docs/metal-wgsl-extensions.md  # Metal の device の enable・requires の受理と拒否の試験の所在（TASK-1639）
├── docs/wgsl-glsl.md  # WGSL の compute の入口点から GLSL への変換の所在（TASK-2657）
├── docs/wgsl-render-entry-point.md  # WGSL の描画の入口点の解決の所在（TASK-1734）
├── docs/wgsl-stage-interface.md  # WGSL の前段の出力とフラグメントの入力の突き合わせの所在（TASK-1737）
├── docs/wgsl-validated-render-stage.md  # 検証を通った描画の WGSL の入口点の型の所在（TASK-2975）
├── docs/wgsl-compile-diagnostics.md  # WGSL の診断の一覧の所在（TASK-1621）
├── docs/render-target-handle.md  # 描画先の handle の型（`RenderTargetHandle`）と照合の関数（`check_render_target_device`）の所在と、本リポの現状の事実・現状の形（1/4・2/4）・試験（3/4）・完了の条件の確かめ（4/4）・描画の操作越しの確かめ（5/5）・今の値の補い（base 6b35dd9）（TASK-375）
├── docs/graphics-types.md    # 描画の公開の型と操作の trait の所在・現状の形（1/4）・device の口と試験用の device（2/4）・CI への組み込み（3/4）・型の試験（4/4）・完了の条件の確かめ（4/4）・段の表・今の値の補いの索引（TASK-837）
├── docs/graphics-types-supplements.md  # 描画の公開の型の今の値の補い・描画パスの状態の操作の型の試験の補い・今の値の補い（base 2f36d3d）・今の値の補い（base 78c172a）・描画の記録先の破棄の hook（graphics-types.md から分けた）
├── docs/render-pass-types.md  # 描画パスの状態の値の型と範囲つきの描画の範囲の型と検査の所在と、記録の所在・描画パスの状態の値の型と範囲の型と検査（1/4）・描画パスの状態を設定する操作と試験用の device の返し（2/4）・外の crate からの試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 2f36d3d）・束縛の組と動的なオフセットを設定する操作（TASK-838）
├── docs/primitive-state-types.md  # ラスタライズの状態の型と検査の関数の所在（TASK-2221）
├── docs/parity-raster-reference.md  # 点・線・三角形の塗る画素の CPU の参照の描画の所在・動き・受ける入力・確かめ方（TASK-2222）
├── docs/depth-stencil-state-types.md  # 深度・ステンシルの状態の型と検査の関数の所在（TASK-2243）
├── docs/multiview-types.md  # multiview の view のマスクの型の所在（TASK-2203）
├── docs/multisample-state-types.md  # マルチサンプルの状態の型と検査の関数の所在（TASK-2231）
├── docs/vertex-format-types.md  # 頂点形式の型と表の所在（TASK-2210）
├── docs/parity-vertex-reference.md  # 頂点形式の値の CPU の参照の所在と確かめ（TASK-2212）
├── docs/parity-multisample-reference.md  # マルチサンプルの書き込み・alpha to coverage の mask・解決の CPU の参照の所在と確かめ（TASK-2232）
├── docs/parity-depth-stencil-reference.md  # 深度とステンシルの比較・操作・深度バイアスの CPU の参照の所在・規則・断る入力・確かめ方（TASK-2244）
├── docs/draw-gate.md       # 描画の比較の入力・正解の画像・記録の行の所在と振る舞いと確かめ方、Metal の描画の口で描く試験と wgpu で描く腕の流し方、記録の行を集めて合否を出す道具（TASK-855）
├── docs/vertex-layout-types.md  # 頂点バッファの配置の型と検査の関数の所在（TASK-2211）
├── docs/blend-state-types.md  # ブレンドの状態の型と検査の関数の所在（TASK-2236）
├── docs/render-pass-descriptor.md  # 描画パスの記述子の型の所在（TASK-2251）
├── docs/render-pipeline-descriptor.md  # 描画パイプラインの記述子の型と検査の関数の所在（TASK-2260）
├── docs/draw-ops-types.md   # mesh shader の描画の操作と試験用の device の返しの所在と、記録の所在・mesh shader の描画の操作と試験用の device の返し（1/3）・外の crate からの試験（2/3）・完了の条件の確かめ（3/3）・今の値の補い（base 2f36d3d）・今の値の補い（base 801a89d）（TASK-839）
├── docs/render-debug-types.md  # 描画パスのデバッグ用のマーカーとグループの操作の所在・名前の検査・開いたグループの数え・試験用の device の返し・問合せの添字の照らしと遮蔽の offset の計算・外の crate からの試験（TASK-840）
├── docs/render-query-ops.md  # 描画パスの問合せの組の種類と添字の照らしと記録先の数えの所在・種類と添字の照らし・記録先の数え・試験・タイムスタンプの書き込みとパイプライン統計の開始の操作・外の crate からの試験（7/8）・完了の条件の確かめ（8/8）（TASK-840）
├── docs/render-pipeline-binding-layout.md  # compute・描画のパイプラインからの配置の取り出しの所在・返し・試験（TASK-778・TASK-840）
├── docs/graphics-signature-check.md  # 描画の操作の引数と戻りの型を固定する試験の所在と、本リポの現状の事実・署名の型の試験（1/2）・完了の条件の確かめ（2/2）・今の値の補い（base 2f36d3d）（TASK-908）
├── docs/offscreen-target-check.md  # 描画先の大きさとバイト数の純粋関数の所在・振る舞い・対応するテスト・確かめ方・入力の検査（2/4）・境界の入力の試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 2f36d3d）（TASK-374）
├── docs/offscreen-limit-rejection.md  # 描画先の大きさの上限超過を拒む検査と試験の対応の所在・検査の順と比べる値・試験の対応・確かめ方・完了の条件の確かめ（2/2）（TASK-1247）
├── docs/copy-target-check.md  # 描画先からバッファへの写しの書き込み先の検査の所在・振る舞い・対応するテスト・確かめ方・境界の入力の全組の試験（2/2）・完了の条件の確かめ（2/2）・今の値の補い（base 2f36d3d）（TASK-591）
├── docs/surface-types.md     # 表示先の設定の大きさの検査と取得の結果の型の所在と、記録の所在・設定の大きさの検査（1/4）・取得の結果の型（2/4）・取得したテクスチャの型・境界の入力と対応の試験（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 2f36d3d）・今の値の補い（base 801a89d）（TASK-654）
├── docs/surface-mode-types.md  # 表示モードの型と一覧の作り方・解決の所在と、記録の所在・表示モードの型と関数（1/6）・合成の方式の型と関数（2/6）・色空間の型と関数（3/6）・表示モードと合成の方式の全組の試験（4/6）・色空間の全組の試験（5/6）・公開 API の検査と完了の条件の確かめ（6/6）（TASK-2320）
├── docs/surface-config-types.md  # HDR 情報の型（1/5）・提示の時刻の型（1/5）・表示先の能力と設定の型（2/5）・照らしの関数（2/5）・公開テスト（3/5）・公開 API の検査と確かめ（4/5）（TASK-2321）
├── docs/surface-handles.md   # 表示先の作成元と表示先の型の所在・型の関係・表示先の操作と失敗の値・誤りの値・落ちる順・対応するテスト・確かめ方（TASK-654）
├── docs/render-custom-ports.md  # 描画パイプラインと描画パスを利用者の具体型へ戻す行の能力の問合せ（TASK-867）の所在と動き・鍵と値と共通の検査と試験用の device の返し（1/4）・Metal の返しと device に触れない試験（2/4）・Metal の device の要る試験（3/4）・公開の口だけから呼ぶ契約テスト（3/4）・完了の条件の確かめ（4/4）
├── docs/binding-custom-ports.md  # 束縛の組・束縛の組の配置・パイプラインの配置を利用者の具体型へ戻す行の能力の問合せ（TASK-430）の所在・鍵と値と共通の検査・背後実装ごとの返しと試験
├── docs/matrix-types.md      # 行列とベクトルの記述子・範囲の検査・写しの操作の所在・記述子・写しの検査・写しの操作と一時の値・試験・確かめ方（TASK-2754）
```
