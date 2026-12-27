# 記録先の名前（TASK-1918）の所在と本リポの現状

記録先に名前を付ける操作と、名前が GPU の側へ届くかを問う鍵の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1918。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 操作

| 項目 | 値 |
| ---- | -- |
| 定義 | `crates/core/src/execution/submit.rs` の `CommandQueue::set_encoder_label` |
| 公開のパス | `fandhe_silicon_core::execution::CommandQueue` |
| 引数 | 記録先（`&mut CommandEncoder`）と名前（`&str`） |
| feature の条件 | なし |

既定の本体は引数を読まず、`UnsupportedExtensionDefault { op: "set_encoder_label" }` を返す。`CommandQueue` を実装する型が書き足す必要は無い。

## 包む型の転送

| 包む型 | 動き |
| ------ | ---- |
| device を包む型（`crates/core/src/scoped_device.rs`） | 中の同じ操作を 1 回呼ぶ。`Err` の複製を範囲へ入れる |
| 検証の層（[validation-layer](validation-layer.md)） | 名前を照らさず、中の同じ操作を 1 回呼ぶ |
| 試験用の呼び出しの控え（`crates/contract/src/dispatch_call_probe.rs`） | 中へ渡し、控えない |

呼び出しの記録（[device-descriptor](device-descriptor.md)）の行の名前は `queue.set_encoder_label` で、欄は `encoder` だけ。名前の中身は書かない。

## 鍵

`crates/core/src/debug_capability_key.rs`。公開のパスは `fandhe_silicon_core::debug_capability_key`。

| 定数 | 鍵 | 問うこと |
| ---- | -- | -------- |
| `LABEL_DELIVERY` | `cap:LABEL_DELIVERY` | 記録先や資源に付けた名前が、GPU の側の道具から見えるか |
| `DEBUG_CAPABILITY_KEYS` | 上の 1 つだけの一覧 | - |

- 鍵があることは、使えることを意味しない。行の無い表の答えは `UNLISTED_FEATURE_QUERY`
- `STRICT_WEBGPU_COMPLIANCE` の旗があるとき、非対応（理由 `NotSupported`）になる

## 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `dispatch_default_impl` の `set_encoder_label_is_unsupported_by_default` | 既定の本体の値 |
| `scoped_device_forward` の `an_encoder_label_passes_through_the_wrapper_unchanged` | 記録先と名前が変わらずに中へ届く |
| `validation_layer_forward` の `an_encoder_label_passes_through_the_layer_unchanged` | 同上 |
| `device_trace_ops` の `an_encoder_label_is_written_without_its_text` | 記録の行の全文 |
| `debug_capability_keys` の 2 本 | 鍵の文字列・並びと、ほかの一覧と重ならないこと |
| `strict_gate` の `strict_gates_every_extension_key` | 旗があるときの答え |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --all-features --test dispatch_default_impl --test scoped_device_forward --test validation_layer_forward --test device_trace_ops --test debug_capability_keys --test strict_gate
cargo test -p fandhe-silicon-contract --all-features --lib -- dispatch_call_probe
```
