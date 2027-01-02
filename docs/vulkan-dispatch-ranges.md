# Vulkan の背後実装の dispatch が触る範囲の照らし（TASK-2797）の所在と本リポの現状

TASK-2797 の作業のうち、1 つのバッファをカーネルの 2 つの番号に渡すときの照らしと、その所在を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
記録の照らしの全体は [vulkan-dispatch-record](vulkan-dispatch-record.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2797。ポインタのみ）。

## 形

カーネルの事実 `KernelFacts` の `access`（`AccessFacts`）は、書く番号の一覧 `written_slots` と、番号・定数・`dispatch_dims` から
`offset` を起点にした `[始まり, 終わり)` のバイトの範囲を返す関数 `range` を持つ。今の表の行は、どれも `access` が無い。

| `access` | 2 つの番号が 1 つのバッファを指すとき | 記述子の長さ |
| -------- | -------------------------------------- | ------------ |
| 無い | `write_axes` が `Unchecked` でないカーネルは、`offset` を見ずに断る | `offset` から末尾まで |
| 有る | 書く番号の範囲が、ほかの範囲と 1 バイトも重ならなければ通す。読むだけの番号どうしは重なってよい | `offset` から範囲の終わりまで |

範囲は、バッファの先頭からの位置（`offset` に始まりと終わりを足した値）で比べる。

## 返る値

`access` のあるカーネルは、`storage_slots` の順に照らし、次の `InvalidArgument` を返す。下位の API は呼ばず、記録先は変わらない。

| 条件 | 文 |
| ---- | -- |
| 範囲を求められない | `dispatch_ex: accessed range of binding slot <a> cannot be computed` |
| 始まりが終わり以上 | `dispatch_ex: accessed range of binding slot <a> is empty` |
| 終わりが、`offset` より後ろの長さを超える | `dispatch_ex: binding slot <a> is shorter than the <bytes> bytes the kernel uses` |
| `required_bytes` もある行で、終わりが要る長さより小さい | `dispatch_ex: accessed range of binding slot <a> ends before the <bytes> bytes the kernel requires` |
| 全部の番号の後で、書く範囲がほかの範囲と重なる | `dispatch_ex: kernel storage buffer slots <a> and <b> overlap in a shared buffer` |

## 行を足すときの条件

- `range` は、カーネルの実際の読み書きを全部含むこと。`written_slots` に無い番号は書かないこと
- 語の列の `Binding` の番号の集合は `storage_slots` と等しく、その変数の全部が `Aliased` の飾りを持つこと
- `written_slots` に無い番号の変数は、変数か block の member の全部に `NonWritable` の飾りを持つこと
- 飾りをまとめる命令（`OpDecorationGroup`・`OpGroupDecorate`・`OpGroupMemberDecorate`）を使わないこと
- 行を足す PR には、`range` の返す値を、定数と `dispatch_dims` の組ごとに照らす試験が要る

語の列の 3 つの条件は、`compute.rs` の `every_row_with_ranges_declares_its_buffers_as_checked` が固定する。

`Aliased` を求める根拠は次の 2 つ。

| 資料 | 版と節 | 内容の要点 |
| ---- | ------ | ---------- |
| [SPIR-V Specification](https://registry.khronos.org/SPIR-V/specs/unified1/SPIRV.html) | 1.6 Revision 9、2.18.2 Aliasing | Simple・GLSL・Vulkan のメモリモデルでは、`Aliased` の飾りが無い宣言どうしは重ならないと処理系が仮定してよい。`Restrict` は付けても効果が無い |
| [Vulkan Specification](https://registry.khronos.org/vulkan/specs/latest/html/vkspec.html) | 1.4.372、Shader Resource Interface・Appendix B: Memory Model | 同じ set・binding を持つ複数の変数の読み書きは自動では同期されず、`Aliased` の飾りを使うべきとする。device の上の StorageBuffer の参照は、変数が束縛された記述子 |

## 対応するテスト

どれも device に触らない。

| 試験 | 確かめること |
| ---- | ------------ |
| `a_written_range_must_not_share_a_byte_with_another_range` | 接する組と離れた組は通り、1 バイトでも重なれば断る |
| `ranges_are_compared_from_the_start_of_the_buffer` | `offset` を足した位置で比べる。別のバッファは通る |
| `read_only_ranges_may_overlap_each_other` | 読むだけの範囲どうしは通り、書く範囲との重なりは断る |
| `an_empty_or_too_long_range_is_rejected` | 空の範囲、末尾を超える終わり、末尾を超える `offset` |
| `an_uncomputable_range_or_a_huge_end_is_rejected` | 求められない範囲、大きすぎる終わり、束縛の無い番号 |
| `a_range_must_reach_the_required_bytes` | `required_bytes` もある事実は、要る長さより手前で終わる範囲を断る |
| `a_ranged_record_writes_descriptors_only_up_to_the_checked_end` | 記述子の長さが範囲の終わりになる。`access` の無い事実は末尾まで |
| `every_row_with_ranges_declares_its_buffers_as_checked`・`the_ranged_row_reading_rejects_each_missing_condition` | 行の語の列の番号と飾り、その読み取り |
| `rows_without_a_write_axis_check_bind_at_most_one_buffer` | `write_axes` も `access` も重なりを見ない行は、番号が 1 つ以下 |

上の 7 件は `dispatch.rs`、後の 2 行は `compute.rs` の `mod tests` にある。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::dispatch
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib ranged_row
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib every_row_with_ranges
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib rows_without_a_write_axis_check
```
