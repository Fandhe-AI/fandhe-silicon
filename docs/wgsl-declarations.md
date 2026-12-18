# WGSL の宣言の受理（TASK-1625）

private spec 側の記録に従う（ポインタのみ）。

## 所在

- `crates/core/src/wgsl/type_rules.rs`。公開のパスは `fandhe_silicon_core::wgsl`（feature `wgsl`）
- `AddressSpace::from_name(name, access)` は `crates/core/src/wgsl/acceptance.rs`。9 つの綴りの完全一致で、`storage` はアクセスが無ければ `Read`、`storage` のほかにアクセスがあれば `None`

## 型とアドレス空間とテクスチャ型の入口

| 関数 | 入力 | 返し |
| ---- | ---- | ---- |
| `check_scalar_type` | 数値型・変数の空間・`enable` の集合 | `Result<(), ContractError>` |
| `check_opaque_type` | 名前・`vertex_return`・`enable` の集合 | 同上 |
| `check_address_space` | 空間・ステージの集合・書き込みを含むか・`enable` の集合 | 同上 |
| `check_texture_type` | 名前 | 同上 |
| `storage_texel_format` | 形式の綴り | `Option<TextureFormat>` |
| `check_storage_texture_type` | 名前・形式・アクセス・ステージの集合 | `Result<(), ContractError>` |

- 判定の関数は最後の引数の前に `Option<DiagnosticLocation>` を受け、最後の引数は能力
- 照らす順は、表に無い名前、宣言、ステージ、型・アクセスの規則、能力。最初に外れた 1 件だけを返し、能力より前の拒否では能力を問い合わせない
- 拒否は `ContractError::ArtifactRejected`（`kind` は `"wgsl"`）。文言の句は `language item not recognized: `・`language rule not satisfied: `・`language item not supported by device: `
- 空のステージの集合では、ステージの規則と書き込みの機能を当てない
- `check_storage_texture_type` は `Capabilities::texture_format_features` を能力の最後に 1 回だけ呼び、形式ごとの値を返さない device ではどの組も拒む。`requires` の宣言は見ない
- どの関数も状態・ファイル・背後実装に触れず、panic しない。`unsafe`・依存・I/O は無い

## 試験

所在は `crates/core/src/wgsl/type_rules.rs` と `acceptance.rs` の `tests`、`check_scalar_type` の doctest。
形式の綴りの写し、テクスチャ型の名前と能力、宣言・空間・ステージの拒否、書き込みの機能、storage texture の照らす順を、リテラルの期待で確かめる。
