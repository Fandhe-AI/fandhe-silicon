# 確定したときだけバッファへ書く値

TASK-2965。private spec の本文は写さない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 所在

| 物 | 場所 |
| -- | ---- |
| 値を作る操作 | `crates/core/src/memory/ops.rs` の `MemoryOps::write_buffer_with` |
| 確定の口（`doc(hidden)`） | 同じトレイトの `finish_buffer_write`。`StagingWrite::finish` が呼ぶ |
| 確定する値と、その一部へ書く値 | `crates/core/src/memory/staging.rs` の `StagingWrite`・`StagingSlice` |
| ホストの領域（`doc(hidden)`） | 同じファイルの `__BackendStagingRegion` |
| 1 バイトずつの書き口 | `crates/core/src/memory/mapped_range.rs` の `MappedRangeMutIter`・`MappedByteMut`（[mapped-range](mapped-range.md) と共通） |
| 扱わない背後実装の返し | `crates/contract/src/placement_support.rs` の `refuse_staging_write!`（Metal・Vulkan・CUDA）、`crates/contract/src/backend_gl/device.rs`（GL） |
| device を包む型の転送 | `crates/core/src/scoped_device.rs`・`crates/core/src/validation_layer/ops.rs` |

## 操作の形

| 口 | 内容 |
| -- | ---- |
| `MemoryOps::write_buffer_with(dst, dst_offset, size)` | `StagingWrite` を返す。必須の操作で、既定の本体と feature の条件は無い |
| `StagingWrite::finish(self)` | 溜めた中身を宛先へ書く。失敗しても値は使い切る |
| `len()`・`is_empty()` | 書く大きさ（`u64`）と、0 かどうか |
| `slice(offset, len)` | 値の先頭からの相対で絞った `StagingSlice` を返す |
| `copy_from_slice(src)` | 全体へ書く。長さが違えば `InvalidArgument` |
| `write_at(index, value)` | 1 バイトを書く。`index` が長さ以上なら `InvalidArgument` |
| `iter_mut()` | 1 バイトずつの書き口の列を返す |

- `finish` のほかの口は `StagingWrite` と `StagingSlice` の両方が持つ。値の中の位置と長さに整列は求めない。断ったときは何も書かない。
- 宛先へ書くのは `finish` を呼んだときだけ。呼ばずに手放すと宛先は変わらない。
- 領域は 0 で始まる。書かなかったバイトは 0 として宛先へ書く。
- 値は、確定するか手放すまで、書く大きさの分のホストのメモリを持つ。
- 値は宛先のハンドルと device を借りる。値が生きている間の `free`・`destroy` と device の `destroy` は、コンパイルが通らない。
- どちらの型にも、中身を返す口（`Deref`・`Index`・`AsRef` など）は無い。`Debug` は長さだけを出す。

コンパイルが通らない形は、rustdoc の `compile_fail` と、通る例の対で確かめる。

## 実装ごとの返し

| 実装 | 返し |
| ---- | ---- |
| Metal・Vulkan・CUDA・GL の背後実装 | ロスト済みなら `DeviceLost`、違えば `Unsupported`。`op` は 2 つの操作とも `write_buffer_with`。払い出していないハンドルでも同じ |
| 試験用の device（`StubDevice`） | 下の「試験用の device の動き」の節のとおり |
| `ScopedDevice` | 引数を変えずに中の device へ渡す。下の「包む型」の節のとおり |
| `ValidationLayer` | 渡す前に、宛先の用途に `UPLOAD` の申告があるかを照らす。無ければ `ValidationFailed` を返し、中の device を呼ばない |

## 試験用の device の動き

`crates/core/src/stub_device.rs`。次を照らす。長さ 0 でも照らす。照らす順は操作の rustdoc のとおり。

- 別の device のハンドルは `DeviceMismatch`。手放したハンドルと、世代か大きさの違うハンドルは `InvalidArgument`
- 確保のときに `UPLOAD` の用途を申告していなければ `InvalidArgument`。ハンドルの `usage()` は使わない
- 確かめていない問合せの解決先と、対応付け中のバッファは `InvalidArgument`
- 範囲がバッファの外なら `InvalidArgument`。位置と長さが 4 の倍数でなければ `InvalidArgument`
- `finish` も、同じ照らしを全部やり直す。値を作った後に、写したハンドルで解放・破棄した、対応付けた、解決先として投入した、のどれかが起きていれば断り、宛先は変わらない。
- 確定の前に対応付けを解いていれば書く。
- 重なる範囲の値は、`finish` を呼んだ順に宛先へ入る。

## 包む型

`ScopedDevice`・`ValidationLayer` は、中の device が返した値の確定の先を自分に付け替えて返す。確定も包みを通る。

| 型 | 確定のときの動き |
| -- | ---------------- |
| `ScopedDevice` | 失敗を、呼んだスレッドの開いた範囲へ 1 回写す。記録つきなら `memory.finish_buffer_write` の 1 行を書く。欄は `dst`・`offset`・`bytes` |
| `ValidationLayer` | 中が今の世代の `DeviceLost` を返せば、以後の用途の照らしを飛ばす（[validation-layer](validation-layer.md)） |

`MemoryOps` を実装して中の device へ渡す型は、`StagingWrite::__backend_rebind` で自分に付け替える。付け替えないと、確定が包みを通らずに中の device へ届く。

## 試験

| 場所 | 確かめる事 |
| ---- | ---------- |
| `crates/core/src/memory/staging.rs` の単体試験と rustdoc の例 | 0 の初期化・確保の失敗・範囲と長さの照らし・中身を読む書き方がコンパイルエラーになること |
| `crates/core/src/memory/ops.rs` の rustdoc の例 | 値が生きている間にハンドルか device を手放す書き方がコンパイルエラーになること |
| `crates/core/tests/stub_device_memory.rs`・`stub_device_map.rs` | 試験用の device の動き |
| `crates/core/tests/scoped_device_scopes.rs`・`device_trace_ops.rs`・`validation_layer_checks.rs` | 包む型を通した確定 |
| `crates/core/tests/scoped_device_forward.rs`・`validation_layer_forward.rs` | 渡した値が変わらずに中へ届くこと |
| `crates/contract/src/placement_support.rs`・`backend_gl/device.rs` の単体試験 | 背後実装の `Unsupported` と、ロストの後の `DeviceLost` |

## 確かめ方

```text
cargo test -p fandhe-silicon-core --lib memory::staging
cargo test -p fandhe-silicon-core --doc memory::staging
cargo test -p fandhe-silicon-core --doc write_buffer_with
cargo test -p fandhe-silicon-core --features test-support --test stub_device_memory --test stub_device_map -- staging finishing
cargo test -p fandhe-silicon-core --all-features --test scoped_device_scopes --test scoped_device_forward --test device_trace_ops --test validation_layer_checks --test validation_layer_forward
cargo test -p fandhe-silicon-contract --all-features --lib staging_write
cargo test -p fandhe-silicon-contract --all-features --lib backend_gl::device
```
