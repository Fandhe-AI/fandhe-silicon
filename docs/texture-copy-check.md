# テクスチャのコピーの検査（TASK-1947）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。TASK-1947。

## 形式の面ごとのブロックのバイト数（2/6）

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/texture_format.rs` |
| 公開のパス | `fandhe_silicon_core::texture_format::TextureFormat::block_copy_size` |
| feature | 条件なし |

### 署名

```rust
pub fn block_copy_size(&self, aspect: TextureAspect) -> Option<u32>
```

- 選んだ面のブロック 1 つのバイト数を返す。形式の値と aspect だけで決まり、`Result` を返さず、panic しない。
- 形式が持たない面は `None`。
- 深度とステンシルを併せ持つ形式の `All` は `None`。`Depth24Plus` はどの aspect でも `None`。`Depth24PlusStencil8` の `DepthOnly` も `None`。
- 平面の形式（`NV12`・`P010`）は `Plane0`・`Plane1` だけが値を返し、`All`・`Plane2` は `None`。
- 近い形式の値には倒さない。
- `None` の例は関数の doctest が照らす。
