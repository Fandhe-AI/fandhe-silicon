# Metal の背後実装の描画の記録先（TASK-843）の所在と本リポの現状

Metal の背後実装が、記録先に渡された描画先を照らす部品と、描画先の表の項目を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-843。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 描画先の表の項目 | `crates/contract/src/backend_metal.rs` の `imp` の中の `TargetEntry`（テクスチャ・幅・高さ・深度の設定 `Option<DepthConfig>`）。`MetalDevice::targets` の表の値 | 同ファイル |
| 事実の値 | 同ファイルの `TargetFacts`（識別子・幅・高さ・深度の設定。`imp` の外） | 同ファイル |
| 役割 | 同ファイルの `TargetRole`（`Color`・`Depth`。エラーの文に載せる名前は `color`・`depth`） | 同ファイル |
| 表の引き方 | 同ファイルの `resolve_render_target` | 同ファイル |
| 組の照らし | 同ファイルの `check_color_target`・`check_color_and_depth_targets` | 同ファイル |
| 消去の色 | 同ファイルの `DEFAULT_CLEAR_COLOR`・`clear_color_f64` | 同ファイル |
| 試験の module | `backend_metal::offscreen_target_tests`（device に触らない） | 下の「確かめ方」 |

## 描画先の表の項目

- 色の描画先は `depth: None`、深度の描画先は `create_offscreen_target_with_depth` に渡された `DepthConfig` を `Some` で持つ。幅と高さは作成の入力の値。
- 項目は保持するだけで、`create_offscreen_target`・`create_offscreen_target_with_depth` の外から見える振る舞いは変わらない。

## 照らす部品

- `resolve_render_target(op, role, handle_device_id, own_device_id, id, find)`: device の識別子が違えば `DeviceMismatch`（`find` は呼ばない）。表に無ければ `InvalidArgument`（文に操作の名前と役割の名前）。
- `check_color_target(op, color)`: 色の側が深度の設定を持てば `InvalidArgument`。
- `check_color_and_depth_targets(op, color, depth)`: 色が深度の設定を持つ、深度が深度の設定を持たない、同じ識別子、大きさの違い、の順に当て、最初の原因だけを `InvalidArgument`（文に操作の名前と原因）で返す。
- `clear_color_f64`: 各成分を `f64::from` で広げる。値の検査はしない。

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib backend_metal
```

| 試験 | 内容 |
| ---- | ---- |
| `resolve_rejects_a_foreign_device_without_looking_up` | 識別子が違えば `DeviceMismatch` で `find` を呼ばない |
| `resolve_names_the_operation_and_role_when_missing` | 表に無いとき文に操作の名前と色・深度の名前を含む |
| `resolve_returns_the_table_value` | 表にあれば値を返す |
| `color_target_check_rejects_only_a_depth_target` | 深度の設定の有無の 2 通り |
| `color_and_depth_check_reports_the_first_cause` | 通る組、原因ごとの組、複数に当たるときの最初の原因 |
| `clear_color_widens_each_component` | `DEFAULT_CLEAR_COLOR` の各成分が `f64::from` と等しい |
