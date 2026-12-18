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

## メモリレイアウト

所在は `crates/core/src/wgsl/host_layout.rs`。公開のパスは `fandhe_silicon_core::wgsl`（feature `wgsl`）。

| 名前 | 入力 | 返し |
| ---- | ---- | ---- |
| `HostLayout::scalar`・`vector`・`matrix`・`array`・`structure` | 数値型・成分数・個数・`StructMember` の列 | `Result<HostLayout, ContractError>` |
| `HostLayout::align`・`size` | なし | 整列と大きさ（実行時の長さは `None`） |
| `StructMember::new`・`with_size`・`with_align` | 型の値と `@size`・`@align` | `StructMember` |
| `check_host_layout` | 組み立てた値・アドレス空間 | `Result<(), ContractError>` |

- 型の木は作らず、値を下から順に組み立てる。再帰の関数は無い。`atomic<T>` は `T` の値を使う
- 組み立ての中の照らす順は、型（`type`）、レイアウト（`layout`）。`check_host_layout` の照らす順は、空間、アクセス、レイアウト
- 拒否は `ContractError::ArtifactRejected`（`kind` は `"wgsl"`）。文言の句は `language rule not satisfied: `。語は種類の名前（`scalar`・`vector`・`matrix`・`array`・`struct`）で、利用者の名前は載せない。空間の拒否の語は空間の綴り
- 位置の前置きは付かない。能力は問い合わせない
- uniform の規則に外れる値は組み立てを通り、`check_host_layout` で返す
- 計算は全部 `checked_*`。溢れるか、大きさ・offset が `i32::MAX` を超えたら `layout` で拒む。どの関数も panic しない。`unsafe`・依存・I/O は無い

所在の試験は `host_layout.rs` の `tests` と `HostLayout` の doctest。
数値型・ベクトル・行列の表、配列・構造体の大きさ、uniform の規則、属性、実行時の長さ、溢れの境、空間、深い入れ子を、リテラルの期待で確かめる。
