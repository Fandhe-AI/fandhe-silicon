# Metal の metallib の作成の再現の試験（TASK-498）の所在と本リポの現状

TASK-498 の作業のうち、同じ MSL から Metal のツールチェーンで作る metallib の再現の試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-498。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 試験のファイル | `crates/contract/tests/backend_metal_metallib_repro.rs` | 同左 |
| `[[test]]` の feature | `backend-metal` | `crates/contract/Cargo.toml` |
| cfg | 試験のファイルは `target_os = "macos"`。macOS 以外では 0 件 | 下の「確かめ方」 |
| 製品のコード | 変えない。試験は `xcrun` と `fandhe_silicon_core::hash` の SHA-256 だけを使う | `git diff --name-only` |

## 部品と直列の試験（1/4）

### 部品

| 部品 | 動き |
| ---- | ---- |
| `ScratchDir` | `std::env::temp_dir()` の下に、プロセス ID と呼び出しごとの連番を含む名前で `create_dir` する。既にある名前なら失敗する。`Drop` で中身ごと消す |
| `run_bounded` | コマンドを起動して終わりを短い間隔で見る。1 コマンドあたり 120 秒を超えたら自分の子を `kill` して回収し、panic する。標準出力は捨て、標準エラーは一時ディレクトリのファイルへ向ける。0 以外の終了は標準エラーの中身を載せて panic する |
| `compile` | MSL を `.metal` に書き、`/usr/bin/xcrun -sdk macosx metal -c -fmetal-math-mode=safe -o <air> <metal>`、`/usr/bin/xcrun -sdk macosx metallib -o <metallib> <air>` を順に流し、`.air` と metallib のバイト列を返す |

3 演算（`gemm`・`topk`・`relu`）の MSL は、`crates/contract/src/backend_metal.rs` の同名の定数と同じ字句をファイルの中に写している。

### 試験

2 本とも `#[ignore]` が付く。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `serial_metallibs_of_the_three_kernels_are_identical` | 3 演算それぞれを、別々の一時ディレクトリで 2 回、順に作る | 2 つの metallib の SHA-256 が一致する |
| `a_metallib_holds_no_absolute_path_and_an_air_does` | `relu` を 1 つの一時ディレクトリで作る | metallib のバイト列に一時ディレクトリの絶対パス（UTF-8）が含まれず、`.air` のバイト列には含まれる |

### 出力の行

1 本目は演算ごとに標準出力へ 1 行出す。

```text
repro serial op=<gemm|topk|relu> sha256=<64 桁の 16 進> same=<true|false>
```

## 確かめ方

```bash
cargo clippy -p fandhe-silicon-contract --all-targets --no-default-features --features backend-metal -- -D warnings
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --no-default-features --features backend-metal -- -D warnings
cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_metallib_repro
```

macOS 以外では最後のコマンドは 0 件になる。macOS では 2 本が ignored になる。
