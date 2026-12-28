# バッファの対応付けの操作

TASK-2959。private spec の本文は写さない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 所在

| 物 | 場所 |
| -- | ---- |
| 4 つの操作 | `crates/core/src/memory/ops.rs` の `MemoryOps` の `map_async`・`unmap`・`mapped_range`・`mapped_range_mut` |
| 向きと整列の検査 | `crates/core/src/memory/alignment.rs` の `MapMode`・`validate_map_alignment` |
| ビューの型 | `crates/core/src/memory/mapped_range.rs`（[mapped-range](mapped-range.md)） |
| device を包む型の転送 | `crates/core/src/scoped_device.rs`・`crates/core/src/validation_layer/ops.rs` |

## 操作の形

| 操作 | ハンドルの受け方 | 返し |
| ---- | ---------------- | ---- |
| `map_async` | 共有の借用 | コールバックを 1 回呼ぶ。native では `Send` を求め、wasm32 では求めない |
| `unmap` | 排他の借用 | `Result<(), ContractError>` |
| `mapped_range` | 共有の借用 | `MappedRange`。device の借用も持つ |
| `mapped_range_mut` | 排他の借用 | `MappedRangeMut`。device の借用も持つ |

- 4 つとも必須で、既定の本体と feature の条件は無い。
- 範囲・束縛の値・ビューが生きている間の `unmap` と `mapped_range_mut`、ビューが生きている間の `free` と device の `destroy` は、コンパイルが通らない。rustdoc の `compile_fail`（`E0499`・`E0502`・`E0505`）と、通る例の対で確かめる。

## 実装ごとの返し

| 実装 | 返し |
| ---- | ---- |
| Metal・Vulkan・CUDA・GL の背後実装 | ロスト済みなら `DeviceLost`、違えば `Unsupported`（`op` は操作の名前）。引数は照らさない。`map_async` は呼び出しの中でコールバックに渡す |
| 試験用の device（`StubDevice`） | 下の「試験用の device の動き」の節のとおり |
| `ScopedDevice`（`__backend_scoped` の包み） | 引数を変えずに中の device へ渡す。記録つきなら 1 行を書く。`map_async` の行は結果が届いた時点で書き、`write` は書き込みの向きなら 1 |
| `ValidationLayer` | 引数を変えずに中の device へ渡す。`map_async` だけ、渡す前に用途を照らす（読み出しは `MAP_READ`、書き込みは `MAP_WRITE`）。食い違えばコールバックに `ValidationFailed` を渡し、中の device を呼ばない |

`FEATURE_MAPPABLE_PRIMARY_BUFFERS` の問合せの値（[metal-capability-query](metal-capability-query.md)・[cuda-capability-query](cuda-capability-query.md)）は device の性質から決まり、Metal と CUDA では `S2` になる device がある。その device でも、4 つの操作は `Unsupported` を返す。

## 試験用の device の動き

`crates/core/src/stub_device.rs`。照らす順と拒む条件は、4 つの操作の rustdoc のとおり。

| 項目 | 動き |
| ---- | ---- |
| `map_async` | 呼び出しの中で済ませ、錠を放してからコールバックを 1 回呼ぶ |
| ビューの位置 | バッファの先頭から数える。部分範囲の対応付けでも同じ |
| 読み取り用のビュー | 対応付けた範囲の写しを貸す。写しは対応付け 1 回につき 1 つで、同じ対応付けのビューが共有し、device を落とすときに解放する |
| 書き込み用のビュー | 0 で埋めた新しい置き場を貸す。書いた値はバッファの中身に入らない。置き場は取得ごとに、その長さだけプロセスの終わりまで残る |
| 書き込み用のビューを貸したことがあるバッファ | `download_*` と読み出しの向きの `map_async` が `Unsupported`。範囲と状態の照らしが先。`upload` で上書きしても変わらず、`free`・`destroy` まで続く。長さ 0 のビューも同じ |
| 対応付け中 | `upload`・`download_*`・`map_async` と、そのバッファを問合せの解決先に使う投入が `InvalidArgument` |
| 確かめていない解決先 | `map_async` が `InvalidArgument`（`upload` と同じ） |
| 貸し出し中の `free`・`destroy` | 受けて、表から外す。後から落としたビューは何も変えない。`pending_release_count` は `None` のまま |
| 能力の問合せ | `FEATURE_MAPPABLE_PRIMARY_BUFFERS` は、プロファイルによらず `S2`・理由なし・根拠なし |

## `STRICT_WEBGPU_COMPLIANCE` を持たせた device

旗は 4 つの操作を拒まない。確保の `allocate` と `allocate_transient` は、WebGPU が認めない用途の併用を、中の device を呼ばずに `Unsupported`（`op` は呼んだ操作の名前）で拒む。旗が無ければ、併用を制限しない。

| 用途 | 併用できる用途 |
| ---- | -------------- |
| `MAP_READ` | `UPLOAD` だけ |
| `MAP_WRITE` | `DOWNLOAD` だけ |

判定は `crates/core/src/scoped_device/gate.rs`。`FEATURE_MAPPABLE_PRIMARY_BUFFERS` の問合せは旗の下で `Unsupported` になるが、上の表の用途のバッファは対応付けの操作に渡せる。

## 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `crates/core/tests/memory_map_ports.rs` | 包む 2 つの型で、引数・返しの値・ビューの中身・失敗の値が変わらない |
| `crates/core/tests/stub_device_map.rs` | 上の節の動きと、4 つの操作の拒む条件と順 |
| `crates/core/tests/scoped_device_strict.rs` の `strict_accepts_only_the_four_mapping_usages_webgpu_has` | 対応付けの用途を含む用途の組の全部で、旗の下で通るのが 4 組だけであることと、旗が無ければ全部通ること |
| `crates/core/tests/stub_device_map.rs` の `strict_devices_map_the_buffers_they_accept` | 旗の下で、通る 4 組のバッファを対応付けられること |
| `crates/core/tests/device_trace_ops.rs` の `a_mapping_line_carries_the_direction_and_the_range` | 記録の行の字句 |
| `crates/core/tests/validation_layer_checks.rs` の `map_async_checks_the_usage_of_its_direction`・`a_loss_reported_by_unmap_or_a_view_stops_the_checks` | 用途の照らしと、`DeviceLost` を受けた後に照らしが止まること |
| `crates/contract/tests/memory_map_ports_source.rs` | Metal・Vulkan・CUDA の背後実装の本体が上の表の形であること（ソースを読む。device は開かない） |
| `crates/contract/src/backend_gl/device.rs` の単体試験 `every_other_operation_is_unsupported_and_calls_no_gl_function`・`a_missing_mark_loses_the_device_and_a_release_still_deletes_later` | GL の背後実装の返し（ロストの前は `Unsupported`、後は `DeviceLost`）。模擬の GL を使う |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --all-features --test memory_map_ports --test stub_device_map --test device_trace_ops --test scoped_device_strict --test validation_layer_checks
cargo test -p fandhe-silicon-contract --test memory_map_ports_source
cargo test -p fandhe-silicon-contract --features backend-gl --lib backend_gl::device
cargo test -p fandhe-silicon-core --all-features --doc memory::ops
make doctest-error-code-check
```
