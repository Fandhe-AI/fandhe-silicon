# 検出手段の一覧表（TASK-1084）の所在と現状の事実

検出手段の一覧表の現状について、本リポのコードと公開テストから説明できる事実を記録する。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1084。ポインタのみ）。spec の本文・値・規則は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

親 Issue は #1453。

## 一覧表の型と 1 行の JSON（1/4）

### 所在

| 物 | パス |
| -- | ---- |
| 経路・列・状態・一覧表・エラーの型と JSON の組み立て | `measure/crates/detect/src/means_table.rs` |

この module は件数を数えず、ラベルを付けない。ファイル・環境変数・時計を使わない。

### 経路・列・状態

| 型 | 値と JSON の名前 |
| -- | ---------------- |
| `TableRoute`（`ALL` はこの順） | `metal`・`vulkan`・`cuda`・`interop` |
| `Column`（`ALL` はこの順） | `Means(D1)`〜`Means(D9)` が `d1`〜`d9`、最後に `Reach` が `reach` |
| `StateKind` | `applied`・`not-applicable`・`not-run`・`not-applied` |

| `CellState` | `kind()` | 持つ値 |
| ----------- | -------- | ------ |
| `Applied` | `Applied` | 変異体の件数 |
| `NotApplicable` | `NotApplicable` | なし |
| `NotRun` | `NotRun` | 理由と変異体の件数 |
| `NotApplied` | `NotApplied` | なし |

`MeansTable::new` の表は全 40 セルが `NotApplied` で始まる。測定の ID は `[A-Za-z0-9_-]` の 1〜32 字で、違えば `TableError::InvalidId`。

### `set` が `Err` を返す入力

検査は上から順に行い、`Err` のときは表を変えない。成功すれば同じ組でも置き換える。組ごとに拒む規則は持たない。

| 入力 | 返る `TableError` |
| ---- | ----------------- |
| `NotRun` の理由が `[a-z0-9-]` の 1〜40 字でない | `InvalidReason` |
| `Applied`・`NotRun` の件数が 0 | `ZeroCount` |

### 1 行の JSON

`MeansTable::render_json` は 1 行で、末尾の改行は無い。形は `{"id":"<id>","cells":[<セル>×40]}`。セルは `TableRoute::ALL` の順の中に `Column::ALL` の順で並ぶ。

| キー | 値 |
| ---- | -- |
| `route` | 経路の名前 |
| `column` | 列の名前 |
| `state` | 状態の名前 |
| `mutants` | `Applied`・`NotRun` は件数、ほかは `null` |
| `reason` | `NotRun` は理由の文字列、ほかは `null` |

ID と理由は形の検査を通った値だけなので、エスケープしない。小数・ラベルは出さない。

### 確かめ方

```bash
cargo test --manifest-path measure/Cargo.toml --locked -p measure-detect --lib means_table
make measure-verify
```
