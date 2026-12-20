# WGSL の検証（TASK-1619）

private spec 側の記録に従う（ポインタのみ）。

## 所在

`crates/core/src/wgsl/validate.rs`。feature `wgsl` の裏にあり、crate の中だけで使う。公開のパスは無く、本番の経路からは呼ばれない。

## 入口と土台

- 入口は検査を通したモジュール（`CheckedModule`）を受ける
- 失敗は位置つきの診断 1 件で、`ArtifactRejected`（`kind` は `wgsl`）に写せる
- 入口点ごとに届く関数と、宣言ごとの段の和を求める
- 全部の関数の本体を型づけの流れで 1 回たどる
- 手数に上限があり、超えると固定の句で拒否する
- 規則だけを照らす能力の値を、crate の中に持つ

試験は `validate.rs` の `tests` にある。
