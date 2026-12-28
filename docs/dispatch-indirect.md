# グループの数をバッファから読む dispatch の操作

`CommandQueue::dispatch_indirect_ex` の引数・既定の本体・包む型の転送・Metal の動き・CUDA の動き・試験・確かめ方・Metal の確かめ。
対応は TASK-807・TASK-777（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 値 |
| ---- | -- |
| 定義 | `crates/core/src/execution/submit.rs` の `CommandQueue::dispatch_indirect_ex` |
| 公開のパス | `fandhe_silicon_core::execution::CommandQueue` |
| feature の条件 | なし |
| 引数の値の型 | `DispatchIndirectArgs`（12 バイト。[indirect-args-types](indirect-args-types.md)） |

既定の本体を持ち、`CommandQueue` を実装する型が書き足す必要は無い。`dyn CommandQueue` 越しに呼べる。

## 引数

`dispatch_ex` の `dispatch_dims` を、次の 2 つに代えた並び。ほかの引数の型は `dispatch_ex` と同じ。

| 引数 | 型 | 意味 |
| ---- | -- | ---- |
| `indirect` | `&BufferHandle` | グループの数（x・y・z の `u32`。リトルエンディアンの 12 バイト）を置いたバッファ。`bindings` とは別の引数で渡し、`bindings` の並びには数えない |
| `indirect_offset` | `u64` | `indirect` の中の開始位置（バイト） |

## 既定の本体

引数を読まず、`dispatch_ex` も呼ばず、`UnsupportedExtensionDefault { op: "dispatch_indirect_ex" }` を返す。

## 包む型の転送

| 包む型 | 動き |
| ------ | ---- |
| device を包む型（`crates/core/src/scoped_device.rs`） | 中の同じ操作を 1 回呼ぶ。`Err` の複製を範囲へ入れる |
| 検証の層（[validation-layer](validation-layer.md)） | 束縛の用途（`STORAGE`）を並びの順に、続けて `indirect` の用途（`INDIRECT`）を照らしてから、中の同じ操作を 1 回呼ぶ |
| 試験用の呼び出しの控え（[metal-dispatch-bindings](metal-dispatch-bindings.md)） | 中へ渡し、束縛・定数を 1 件控える。`indirect` は控えない |

呼び出しの記録（[device-descriptor](device-descriptor.md)）の行の名前は `queue.dispatch_indirect_ex`。
欄は `encoder`・`pipeline`・`indirect`・`indirect_offset`・`slot`・`buffer`・`offset`・`constants`・`threads_x`・`threads_y`・`threads_z`・`threadgroup_memory` の順で、
`slot`・`buffer`・`offset` は束縛の数だけ繰り返す。

## Metal の動き

`MetalDevice` が既定の本体を上書きする。記録の値と表を引く前の照らしは `crates/contract/src/backend_metal/indirect_dispatch.rs`、
記録と投入は `crates/contract/src/backend_metal.rs` の `record_dispatch`（`dispatch_ex` と共通）・`prepare_groups`・`encode_run`。

記録の時点に、次の順で照らす。拒否は記録先を変えない。

| 順 | 照らすもの | 食い違ったときの値 |
| -- | ---------- | ------------------ |
| 1 | device を失っていないか・記録先が開いているか | `dispatch_ex` と同じ |
| 2 | `limits().max_dispatch_dims` のどの次元も `u32::MAX` か（`MetalDevice` を開いて得た device はいつも満たす） | `Unsupported` |
| 3 | パイプライン・束縛・`indirect` がこの device のものか | `DeviceMismatch` |
| 4 | `indirect_offset` が 4 の倍数か、続けて 12 バイトが `indirect` に収まるか | `InvalidArgument` |
| 5 | パイプライン・束縛・`indirect` が表にあるか、`indirect` の大きさが確保の長さと同じか | `InvalidArgument` |
| 6 | 束縛の用途（`STORAGE`）、続けて `indirect` の用途（`INDIRECT`） | `InvalidArgument` |
| 7 | グループの数を除く引数の値・能力の要求・読み戻しの待ち（`indirect` を含む） | `dispatch_ex` と同じ |
| 8 | 束縛と `indirect` のバッファが、対応付けの待ちの間でも対応付け中でもないか | `InvalidArgument` |

- グループの数は GPU が dispatch の開始の直前に読む。同じ記録先の前の dispatch が書いた数を読み、その dispatch 自身の書き込みは自分の数に影響しない
- グループの数の値は照らさない。0 の次元があれば何も実行されず、エラーも返らない
- `indirect` は、束縛のバッファと同じに、投入が終わるまで使用中に数える（書き込みの拒否・解放の保留）。投入の前に解放していれば、投入が `InvalidArgument` を返し、何も積まない
- 1 つのバッファを束縛と `indirect` の両方に渡せる
- 記録した計算の dispatch を製品のビルドの投入が通さないことは `dispatch_ex` と同じ（[metal-dispatch-record](metal-dispatch-record.md)）

## CUDA の動き

記録は `crates/contract/src/backend_cuda.rs`、グループの数の照らしと読み戻しは `crates/contract/src/backend_cuda/indirect_dispatch.rs`。

### 記録の時点の照らし

照らす順は次のとおり。どの拒否も記録先を変えない。グループの数は照らさない。

| 順 | 照らすこと | 拒否の値 |
| -- | ---------- | -------- |
| 1 | device のロスト | `DeviceLost` |
| 2 | 記録先がこの device で開いていること | `InvalidArgument` |
| 3 | パイプライン・束縛・`indirect` がこの device のものであること | `DeviceMismatch` |
| 4 | `indirect_offset` が 4 の倍数であること | `InvalidArgument`（`is not a multiple of 4`） |
| 5 | 12 バイトが `indirect.size()` に収まること | `InvalidArgument`（`buffer range end`） |
| 6 | パイプライン・束縛・`indirect` が表にあること | `InvalidArgument` |
| 7 | 束縛の用途 `STORAGE`、`indirect` の用途 `INDIRECT` | `InvalidArgument` |
| 8 | 残りは `dispatch_ex` と同じ（`dispatch_dims` の照らしを除く） | `dispatch_ex` と同じ |

`dispatch_ex` と共通の照らしの文は `dispatch_ex: ` で始まる。

### 投入

- 記録の順に積み、`dispatch_indirect_ex` の記録ごとに、積む直前に stream を同期して 12 バイトを読み、その数で起動する
- 読む値は、その dispatch より前に積んだ書き込みを反映した中身。同じ dispatch が `indirect` に書いても、その dispatch の数は変わらない
- どれかの次元が 0 か `limits().max_dispatch_dims` を超えれば、その dispatch は何も実行せず、エラーも返さない。後ろの記録はそのまま走る
- `indirect` には `allocate_transient` で確保したバッファ（[transient-buffer](transient-buffer.md)）も渡せる。`indirect_offset` と範囲は、そのバッファの先頭と長さで数える
- 読み戻しの失敗は `BackendFailure`（`op` は `memcpy_dtoh`・`synchronize`。ロストに当たるものは `DeviceLost`）で返す。先に積んだ記録は戻さない
- 投入の前に `indirect` を `free` すると、投入は何も積まずに `InvalidArgument` を返す。投入した後に `free` したバッファは、束縛と同じく、投入が終わってから解放する

### 同期点

`dispatch_indirect_ex` の記録を含む `submit`・`submit_many` は、その記録の手前までに stream に積んだ仕事（前の投入を含む）の完了を待つ。自分の投入の完了は待たない。
待つ間は device の表の錠を持つので、ほかのスレッドの `poll`・`free`・`allocate`・`submit` と、期限つきの `wait_blocking` も、その間は進まない。

故障の差し込みの門（`arm_gate`）は、この記録を含む投入では、記録の列を積んだ後・終了の event の前に積む。投入は門が開くまで `Pending` のまま戻る。
先の投入の門が閉じたままなら、門の待ちの上限（500 ms）か `open_gate` まで待つ。

カーネルを走らせる門は `dispatch_ex` と同じで、単体の試験のビルドの外では、この記録を含む投入を `Unsupported`（`op` は `submit`）で拒む。

## 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `dispatch_default_impl` の `dispatch_indirect_ex_is_unsupported_by_default` | 既定の本体の値。`dispatch_ex` は 0 回 |
| `scoped_device_forward` の `an_indirect_dispatch_passes_through_the_wrapper_unchanged` | `indirect`・`indirect_offset`・大きさが変わらずに中へ届く |
| `validation_layer_forward` の `an_indirect_dispatch_passes_through_the_layer_unchanged` | 同上 |
| `validation_layer_checks` の `dispatch_indirect_ex_checks_the_bindings_then_the_arguments_buffer` | 用途の照らしの順。食い違えば中を呼ばない。両方の用途を持つ 1 つのバッファは束縛と `indirect` の両方に渡せる |
| `device_trace_ops` の `an_indirect_dispatch_is_written_with_its_arguments_buffer` | 記録の行の全文 |
| `backend_metal/indirect_dispatch.rs` の単体の試験 8 本 | Metal の照らしの順と文・使用中の数え方・解放済みの拒否・製品の投入の門（device に触らない） |
| `backend_metal/imp/indirect_dispatch_device_tests.rs` の 8 本 | 直接の dispatch との一致・前の dispatch が書いた数・自分の数の書き換え・65,535 を超える数・0・拒否・使用中の扱い（Metal の device が要る。`#[ignore]` 付き。1 本は feature `fault-injection` が要る） |
| `backend_cuda` の `indirect_dispatch::tests`（device に触らない） | 触るバッファに数えること・解放済みの拒否・カーネルの門・解決先の照らし・門の位置・0 と上限の扱い・記録の時点の順 |
| `backend_cuda` の `indirect_dispatch_device_tests`（`#[ignore]`） | 直接の dispatch との出力の一致・前の dispatch が書いた数・自分の数を書き換える dispatch・0 と上限の超過・拒否・門・読み戻しの失敗・一時資源を `indirect` に使うときの位置と範囲と解放の保留 |

包む型がどの method も転送することは、`scoped_device_forward`・`validation_layer_forward` の `every_declared_method_is_forwarded` と、`dispatch_call_probe` の `the_probe_forwards_every_method_of_the_traits` が確かめる。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --all-features --test dispatch_default_impl --test scoped_device_forward --test device_trace_ops --test validation_layer_forward --test validation_layer_checks
cargo test -p fandhe-silicon-contract --all-features --lib -- dispatch_call_probe backend_metal::indirect_dispatch
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,fault-injection --lib -- backend_cuda::indirect_dispatch
```

CUDA の device の要る試験は、最後の行に `--ignored` を足して流す。

## Metal の確かめ（TASK-777 の 6/6）

base は `379cf402`。device の要る試験は、宣言の数だけを数える。

| 段 | PR | squash |
| -- | -- | ------ |
| 2/6 | #23195 | `c6dd2942` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | base の `indirect_dispatch.rs` と `indirect_dispatch_device_tests.rs` の `#[test]`・`#[ignore` の属性の行を数える | 出力 (1)。8・0 行と 8・8 行 |
| (2) | device に触らない試験 | 出力 (2) のコマンド | 出力 (2)。失敗は 0 |
| (3) | 依存と CI の設定 | `c6dd2942` の親との差と `make deps-check` の終了コード | 出力 (3)。差は 0 |
| (4) | unsafe | `c6dd2942` の親との `crates` の差の `unsafe` を含む行を数え、個数の表の差を出す | 出力 (4)。`unsafe` のブロックが 1 つ増え、`backend_metal.rs` のブロックは 29 から 30 |
| (5) | CI | `4e7ae725` の main の push の run | 出力 (5)。success |

出力 (1):

```text
$ for f in src/backend_metal/indirect_dispatch.rs src/backend_metal/imp/indirect_dispatch_device_tests.rs; do echo "$f $(git show 379cf402:crates/contract/$f | grep -c '^ *#\[test\]') $(git show 379cf402:crates/contract/$f | grep -c '^ *#\[ignore')"; done
src/backend_metal/indirect_dispatch.rs 8 0
src/backend_metal/imp/indirect_dispatch_device_tests.rs 8 8
```

出力 (2)（Linux で実行。`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::indirect_dispatch
running 8 tests
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 647 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ git diff --stat c6dd2942^ c6dd2942 -- Cargo.lock deps-approved.toml deny.toml Cargo.toml '*/Cargo.toml' .github | wc -l
0
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ git diff -U0 c6dd2942^ c6dd2942 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep unsafe
+                    unsafe {
$ git diff -U0 c6dd2942^ c6dd2942 -- crates/contract/tests/backend_metal_unsafe_count.rs | grep -E '^[-+] +(block|func): '
-            block: 29,
+            block: 30,
```

出力 (5)（squash が run の commit の祖先であることの終了コードと、run の結果と、macOS の job のログにある試験の名前の数。名前は重なりを除く）:

```text
$ for c in c6dd2942; do git merge-base --is-ancestor $c 4e7ae725; echo "$c exit=$?"; done
c6dd2942 exit=0
$ gh run view 52300449091 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
4e7ae725a93b12110bb7e1952ec2cab541dadc1a
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ gh run view --job 161752299202 --log | grep -oE 'backend_metal::(indirect_dispatch::tests|imp::indirect_dispatch_device_tests)::[a-z0-9_]+ \.\.\. (ok|ignored|FAILED)' | sort -u | sed 's/::[a-z0-9_]* \.\.\. / /' | sort | uniq -c | sed "s/^ *//"
8 backend_metal::imp::indirect_dispatch_device_tests ignored
8 backend_metal::indirect_dispatch::tests ok
```
