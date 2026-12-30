# Metal の背後実装の描画先からバッファへの写し（TASK-597）の所在と本リポの現状

`GraphicsOps::copy_target_to_buffer` が、色の描画先の画素をバッファへ写す記録を積む。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-597。ポインタのみ）。

## 所在

置き場は全部 `crates/contract/src/backend_metal.rs`。

| 項目 | 事実 |
| ---- | ---- |
| 記録するビルド | `TARGET_COPY_ENABLED`（`cfg!(test)`）。この crate の単体試験のビルドだけが記録する |
| 記録の時点の照らし | `check_target_copy_record` |
| 記録した 1 件 | `TargetCopyRecord`（`EncoderRecord::TargetCopy`・`RecordSegment::TargetCopy`） |
| 投入の時の照らし | `check_recorded_target_copy` |
| 描画先に中身があるか | `TargetContents`（`AttachmentContents` に面 1 つを登録し、最後に書いた投入の通し番号を持つ） |
| 積み方の計画 | `target_copy_plan` |
| 積み込み | `prepare_target_copy`・`encode_target_fill`・`encode_target_copy` |
| 試験 | `target_copy_tests`（device に触らない）、`render_submit_device_tests::target_copies`（device の要る試験）、`render_submit_device_tests::pixels` の `drawn_pixels_start_at_a_nonzero_destination_offset`（device の要る試験） |

## 製品のビルド

ロスト、描画先の device の順に照らし、当たらなければ `Unsupported { op: "copy_target_to_buffer", .. }` を返す。記録先・表・バッファには触れない（[metal-foreign-target](metal-foreign-target.md)）。
製品のビルドが通すバッファのコピーとクリアだけの投入に、この写しは入らない（`only_buffer_copies_and_clears`）。

## 記録の時点の照らす順

以下は、単体試験のビルドの動き。先に当たった 1 つだけを返し、拒否は記録先を変えない。

| 段 | 内容 | 当たったときの返し |
| -- | ---- | ------------------ |
| 1 | ロスト | `DeviceLost` |
| 2 | 描画先の device、`dst` の device | `DeviceMismatch` |
| 3 | 記録先が開いている | `InvalidArgument` |
| 4 | 描画先が表にある | `InvalidArgument` |
| 5 | `dst` が表にあり、世代と長さが合う | `InvalidArgument` |
| 6 | 描画先が色である（深度の描画先は拒む） | `InvalidArgument` |
| 7 | `dst` の用途に `UPLOAD` がある | `InvalidArgument` |
| 8 | 範囲（[copy-target-check](copy-target-check.md)）、続けて、中間のバッファを使うときの大きさの計算のあふれ | `InvalidArgument` |
| 9 | `dst` が `download_async` の読み戻しを待っていない | `InvalidArgument` |

`dst_offset` の整列は照らさず、どの値も受け付ける。

## 投入の時の動き

- 記録の後に描画先を破棄したか `dst` を解放していれば、`InvalidArgument` で何も投入しない。投入の後の手放しは、その投入が終わるまで遅らせる。
- 書いた投入の無い描画先と、最後に書いた投入が失敗と分かっている描画先は、同じコマンドバッファの先頭で 0 で埋める。順は記録した順ではなく投入した順で見る。描画の投入は、描画先の全体を書いたものとして扱う。
- 最後に書いた投入が走っている途中なら埋めない。その投入が後で失敗したときに写る値は定めない。
- `dst_offset` と行のバイト数（幅 × 1 画素のバイト数）がどちらも 256 の倍数なら、描画先から `dst` へ直接写す。ほかは、行のバイト数を 256 の倍数へ切り上げた中間のバッファへ写し、固定のカーネルが `dst` へ 1 バイトずつ詰めて写す。
- 書くのは `dst_offset` から幅 × 高さ × 1 画素のバイト数だけで、行の間は空けない。

## 確かめ方

device の要らない試験（Linux でも流れる）:

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib target_copy_tests
```

device の要る試験は `#[ignore]` 付きで、12 本ある（`fault-injection` の無い組では 11 本）。

- `unknown_and_freed_copy_operands_are_rejected_without_recording`: 破棄した描画先・表に無い描画先・解放した `dst`・開いていない記録先は `InvalidArgument` で、記録の件数は変わらず、先に記録した写しは投入できる

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,native-blocking-wait,fault-injection --lib -- --ignored --test-threads=1 render_submit_device_tests::target_copies
```

0 でない `dst_offset` へ写した画素を期待の画像と照らすのは、`render_submit_device_tests::pixels` の `drawn_pixels_start_at_a_nonzero_destination_offset`（TASK-2200）。`#[ignore]` 付きで Metal の device が要り、上の 12 本には入らず、上のコマンドでは流れない。照らす内容は [metal-render-submit](metal-render-submit.md) の「画素の試験」の表にある。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,native-blocking-wait --lib -- --ignored --test-threads=1 render_submit_device_tests::pixels::drawn_pixels_start_at_a_nonzero_destination_offset
```
