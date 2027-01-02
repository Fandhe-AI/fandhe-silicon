# 同梱のカーネルをレビューで照らす点

背後実装がソースに同梱し、`NativeKernelOps::run` か `ComplexOps::record_complex` から走らせるカーネルを、足すとき・変えるときにレビューで照らす点をまとめる（TASK-2968 のポインタ）。
記録の正は private spec 側にある（ポインタのみ）。口の型と動きは [native-kernel-port.md](native-kernel-port.md)、入口ごとの束縛と起動の値は背後実装ごとの文書に置く。

## 対象

| 背後実装 | ソース | 起動の値・params・検査 | 文書 |
| ---- | ---- | ---- | ---- |
| Metal | `crates/contract/src/backend_metal/native_kernels.metal` | `crates/contract/src/backend_metal.rs` の `native_run` | [metal-native-kernels.md](metal-native-kernels.md) |
| CUDA | `crates/contract/src/backend_cuda/native_kernels.cu` | `crates/contract/src/backend_cuda.rs` の `native_run` | [cuda-native-kernels.md](cuda-native-kernels.md) |
| CUDA（複素数） | `crates/contract/src/backend_cuda/complex_kernels.cu` | `crates/contract/src/backend_cuda/complex_ops.rs` | [complex-ops.md](complex-ops.md) |

背後実装に共通の検査は `crates/core/src/native_kernel.rs` の `NativeKernelRequest::check_operands`。

照らすのは、次のどれかを変える PR。

- カーネルのソース（入口・補助の関数・定数）
- 入口名の表・束縛の番号・params の配置
- 起動の値（threadgroup・block の数、1 つあたりの thread の数、threadgroup のメモリ・共有メモリの大きさ）と、投入を分ける計算
- 要求の値・バッファの大きさの検査と、その順

利用者が渡した入力から作るパイプラインと、能力の probe のように作るだけで投入しないソースは対象の外。

## 前提

- 同梱のカーネルを走らせる口は `NativeKernelOps::run` と `ComplexOps::record_complex` だけにする。作ったパイプラインを公開の戻り値・引数・ログへ出さない。
- カーネルに渡す長さ・個数・番号は、検査を通した要求からホストが計算する。検査を通らない値を定数へ入れない。

## 照らす点

入口ごとに、次の 4 つを全部照らす。根拠は、コードの式・関数の名前・試験の名前で書く。書けないものは通さない。

### 1. 範囲

渡したバッファと、threadgroup のメモリ・共有メモリの外を読み書きしないこと。

- 読み書きする添字の式ごとに、取りうる最大の値と、それを抑える条件（カーネルの中の `if` か、ホストの検査の関数）を書ける。
- 要素数を thread の数で切り上げて起動するとき、余りの thread が範囲の外を読み書きしない。
- 出力の要素数の計算が、ホストの検査とカーネルで同じになる（例: 総和の出力は 256 要素ごとに 1 つ）。
- 添字と大きさの計算が、使う整数の幅であふれない。ホストの側は `checked_*` で計算する。
- 剰余・除算の右辺が 0 にならないことを、検査が抑えている。
- 固定の大きさの印のバッファと、threadgroup のメモリ・共有メモリの添字も、同じように書ける。
- 要素の型のバイト数が、カーネルの引数の型とホストの検査で同じ。

### 2. 終わること

- 繰り返しごとに、回数の上限を、定数か、検査を通した値で書ける。device の値（simdgroup の数など）で決まる回数は、その値の上限を書ける。
- 入力の中身で回数が変わる繰り返しは、どの入力でも条件が外れることを書ける。
- バリアは、同じ threadgroup・block の全部の thread が、同じ回数通る。
- ほかの thread が書く値を、上限なしに待つ繰り返しを置かない。
- 例外は、atomic の比較交換が失敗したときだけやり直す繰り返し。回数の上限は書けないので、(1) やり直しは同じ場所の比較交換だけで、ほかの thread の特定の書き込みを待たない、(2) やり直すたびに、比べる値を読み直した値に替える、(3) 1 つの thread が行う加算の回数が、検査を通した値で決まる、の 3 つを書く。今の入口では `fandhe_native_atomic_add_f32_g`（Metal・CUDA）だけ。

### 3. 束縛

- 入力・出力・印・定数の番号が、カーネルの引数とホストの組み立てで同じ。
- params の欄の順・幅・余りの埋め方が、カーネルの構造体とホストのバイト列で同じ。
- 書かない引数は、読むだけの型（`const`）で宣言している。
- 入口名の表の全部の名前がソースにあり、操作と経路の組ごとに 1 つに決まる。
- threadgroup のメモリの番号と大きさが、カーネルの使う分に足りる。
- 出力・印に、ほかの引数と同じバッファを渡した要求を、投入の前に `InvalidArgument` で断る。カーネルの中で、複数の thread が同じ場所を読み書きする所は、atomic の操作かバリアで分ける。

### 4. 要る機能

- カーネルが使う命令・型・言語の版ごとに、要る機能の鍵を書ける。
- 経路 `Native` は、その鍵の答えが足りない device で、投入の前に `Unsupported` を返す。
- 経路 `GpuEmulated` は能力の問合せを見ないので、その背後実装の device ならどれでも使える命令・型だけで書く。
- 言語の版の条件で入口が無くなるときは、パイプラインの作成がエラーを返し、投入に進まない。

## 照らした結果の書き方

PR の本文に、変えた入口ごとの行を持つ表を置く。

| 入口 | 範囲 | 終わること | 束縛 | 要る機能 | 引数の境目の試験 |
| ---- | ---- | ---------- | ---- | -------- | ---------------- |
| （入口名） | （添字の式と、抑える条件） | （繰り返しと、回数の上限） | （番号と params の照らし） | （鍵と、断る場所） | （0・上限・上限を 1 つ超える値の試験の名前） |

- ホストの検査だけを変えたときは、その検査に頼る入口の行を全部書く。
- 該当するものが無い欄は「なし」と理由を書く。空の欄を残さない。
- 引数の境目の試験は、0・上限ちょうど・上限を 1 つ超える値を口に渡し、外れた値が `InvalidArgument` で断られて出力と印が変わらないことを見る。

## 確かめ方

device に触れない検査の試験は、次のコマンドで流れる。

```bash
cargo test -p fandhe-silicon-core --features test-support,native-blocking-wait --test native_kernel_stub
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --lib native_kernel_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib native_kernel_tests
```
