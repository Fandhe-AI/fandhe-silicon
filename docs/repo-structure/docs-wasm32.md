# リポジトリ構造の詳細: docs/ の一覧（wasm32）

`CLAUDE.md` の Repository Structure から移したツリーの行（`docs/` 配下の文書。原文のまま）。ツリーを更新するときはここに書く。索引は [repo-structure-details.md](../repo-structure-details.md)。

```text
├── docs/wasm32-backend-check.md  # 背後実装の feature を付けた wasm32 の検査の所在・行の表・回帰テストとの対応・本リポの現状での実行結果・確かめ方（TASK-238 の 1/2）・依存グラフの記録と完了の条件の確かめ（2/2）・今の値の補い（base 3e32680）
├── docs/wasm32-compile-probe-check.md  # wasm32 のコンパイル試験の検査の所在と、本リポの現状の事実・wasm32 のコンパイル試験の検査と回帰テスト（1/4）・wasm-verify からの呼び出し（2/4）・CI への組み込み（3/4）・完了の条件の確かめ（4/4）（TASK-239）・試験の行と回帰テスト（1/2）・完了の条件の確かめ（2/2）（TASK-553）・検査の関数とハッシュの関数の行（TASK-479）・完了の条件の確かめ（TASK-479）
├── docs/wasm32-node-foundation.md  # wasm32 のビルドと Node での照合の土台の所在と、本リポの現状の事実・別 workspace `wasm/` の所在と検査の入口・Node での照合の土台・arm64 のジョブ・完了の条件の確かめ（6/6）・本リポでの反映の方針（TASK-22）
├── docs/wasm32-node-foundation-size.md  # wasm32 の glue 込みの量の測定（`scripts/wasm-size.sh`）と、その記録・完了の条件の確かめ・export の確かめ・測り直し（TASK-247）
├── docs/wasm32-node-foundation-supplements.md  # wasm32 のビルドと Node での照合の土台の、記録した節の後の今の値の補い（TASK-22）
├── docs/wasm32-web-load-check.md  # web の出力を Node で読み込む検査の所在と、本リポの現状の事実・読み込みの枠と判定（1/4）・ビルドの経路（2/4）・make ターゲットと CI（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 801a89d）（TASK-248）・計算の 10 項目の呼び出しと戻りの判定（5/7）・`wasm-macos` ジョブでの本体の実行（6/7）・完了の条件の確かめ（7/7）・段（5/7〜7/7）
├── docs/wasm32-bundler-load-check.md  # bundler の出力を実際の bundler で読み込む検査の所在と、本リポの現状の事実・記録の所在・道具の導入（TASK-249）・`bundler` の出力の読み込みの検査（2/4）・`wasm-arm64` ジョブでの本体の実行（3/4）・完了の条件の確かめ（4/4）・段（1/4〜4/4）
├── docs/wasm32-glue-exports.md  # wasm32 の glue の export の所在と、本リポの現状の事実・行列積と ISA のビット（1/4）・要素ごとの演算（2/4）・部分 Top-k（3/4）・完了の条件の確かめ（4/4）（TASK-2957）
├── docs/wasm32-native-parity.md  # wasm32 とネイティブの出力の比べの所在と、本リポの現状の事実・入力とネイティブの参照を書き出す道具（1/5）・生成の入力の行と 2 つのビルド（2/5）・GEMM の 9 行（3/5）・出力の保存と数え直し（4/5）・完了の条件の確かめ（5/5）・今の値の補い（base 5ea11ff）（TASK-994）・Node での照合の部分 Top-k の種類（1/4）・部分 Top-k の入力とネイティブの参照（2/4）・部分 Top-k の 10 行（3/4）・完了の条件の確かめ（4/4）（TASK-996）・Node での照合の要素ごと演算の種類（1/4）・要素ごと演算の入力とネイティブの参照（2/4）・要素ごと演算の 8 行（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base 42731d8）・要素ごと演算のネイティブの NEON の比べ（5/5）（TASK-997）・Node での照合の閾値の比べ（1/4）・閾値の比べと共通の道具の突き合わせ（2/4）・simd128 のビルドの `gemm_simd` の 3 行（3/4）・完了の条件の確かめ（4/4）・今の値の補い（base e416527）・ネイティブの NEON の参照と `gemm_simd` の 3 行（5/5）（TASK-995）・Node での照合の特殊値の入力の種類（1/6）・GEMM の 14 ケースの入力と 2 つの参照（2/6）・要素ごと演算と部分 Top-k のケース（3/6）・特殊値の入力の比べと共通の道具の突き合わせ（4/6）・特殊値の入力の 68 行（5/6）・完了の条件の確かめ（6/6）・今の値の補い（base 0f8b01c）・今の値の補い（base fbbd70d）・今の値の補い（base 2f35b9e）（TASK-999）・連鎖の比べ（TASK-1000）
├── docs/wasm32-stub-flow.md  # stub device の代表フローの確かめの所在と、本リポの現状の事実・native の単体試験（1/3）・wasm32 の Node での照合（2/3）・完了の条件の確かめ（3/3）（TASK-642）
├── docs/wasm32-operand-check.md  # 引数の宣言の検査の判定を wasm32 の glue から返す export の所在と、本リポの現状の事実・所在・符号化・判定の ID・export の振る舞い・試験・入力の表（2/4）・Node での比べ（3/4）・完了の条件の確かめ（4/4）・入力の表の残りの行（TASK-427）
├── docs/wasm32-build.md      # wasm32 向けの cdylib（`crates/wasm-abi`）の所在と scalar 版・simd128 版のビルド・2 版の判別と型・cfg の確かめ・現状の事実・CI への組み込み（TASK-237 の 1/4〜4/4）・simd128 の cfg の検査の CI での実行・完了の条件の確かめ（2/2）・今の値の補い（base ed82c18）・今の値の補い（base 2f35b9e）（TASK-2954）・依存の crate の rustdoc JSON での型の照合（1/3）・CI の deny ジョブでの本体の実行（2/3）・完了の条件の確かめ（3/3）（TASK-237）・今の値の補い（base 80164f4）
```
