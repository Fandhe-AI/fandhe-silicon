# Metal の別の device の描画先の拒否（TASK-384）の所在と本リポの現状

別の device で作った描画先の handle を、Metal の背後実装の記録先の作成と、描画先からバッファへの写しの記録に渡したときの拒否を、公開の口だけから確かめる試験の置き場。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。記録の正は private spec 側の記録に従う（ポインタのみ）。

## 記録先の作成の拒否（1/3）

記録先の作成（`create_render_encoder`・`create_render_encoder_with_depth`）は `Result` を返さない。
別の device の handle を渡すと、識別子 0・拒否の値つきの記録先が返り、その記録先への `draw`・`draw_ex` が `Err(ContractError::DeviceMismatch)` を返す。
深度つきは色と深度の 2 つの handle の device の識別子を、表を引く前に両方照らす。

### 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_metal.rs` の `create_render_encoder`・`create_render_encoder_with_depth`・`rejected_render_encoder`・`draw_request` | `git grep -n "fn rejected_render_encoder\|fn draw_request" -- crates/contract/src/backend_metal.rs` |
| 試験 | `crates/contract/tests/backend_metal_foreign_target.rs`（公開の口だけを呼ぶ） | 下の「確かめ方」 |
| feature | `backend-metal`・`graphics`（`crates/contract/Cargo.toml` の `[[test]]`） | 同ファイル |
| cfg | `target_os = "macos"` | 試験のファイルの先頭 |
| ignore の理由 | `touches the Metal device; run only in a dedicated device session` | 試験のファイル |

### 試験

パイプラインと頂点バッファは自 device で作り、描画先だけを別の device のものにする。大きさ・形式・深度の設定は device の間でそろえる。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `a_foreign_color_target_rejects_the_recording_and_draw_reports_a_device_mismatch` | 別の device の色の描画先で `create_render_encoder` | `draw`・`draw_ex` が `DeviceMismatch`。自 device の描画先の記録先の `draw` は `Ok(())` |
| `a_foreign_color_or_depth_target_rejects_create_render_encoder_with_depth` | 色が別・深度が自、色が自・深度が別、両方が別の 3 通り | どれも `draw`・`draw_ex` が `DeviceMismatch`。自 device の組の `draw` は `Ok(())` |
| `a_rejected_target_leaves_the_own_device_usable` | 色だけと深度つきの拒否の後 | 自 device の `draw` が `Ok(())`。拒否を起こしていない別の device の同じ呼び出しと結果が同じ |

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --test backend_metal_foreign_target
```

macOS 以外ではこのファイルは 0 件になる。device の無い macOS では `#[ignore]` の 5 本（1/3 の 3 本と 2/3 の 2 本）が `ignored` と数えられる。
device のある環境で流すときは `-- --ignored` を付ける。

## 描画先からバッファへの写しの拒否（2/3）

`copy_target_to_buffer` に別の device の描画先の handle を渡すと `Err(ContractError::DeviceMismatch)` が返る。
自 device の描画先を渡すと、製品のビルドでは `Unsupported { op: "copy_target_to_buffer", .. }` が返る（単体試験のビルドの記録は [metal-target-copy](metal-target-copy.md)）。

### 所在

| 項目 | 事実 |
| ---- | ---- |
| 実装 | `crates/contract/src/backend_metal.rs` の `copy_target_to_buffer` |
| 試験 | `crates/contract/tests/backend_metal_foreign_target.rs`（公開の口だけを呼ぶ） |

### 試験

記録先と写しの先は自 device で作る。確かめ方は 1/3 の「確かめ方」と同じコマンド。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `a_foreign_target_rejects_copy_target_to_buffer_and_the_encoder_stays_usable` | 別の device の描画先、続けて同じ記録先に `clear_buffer` と自 device の描画先の写し | 最初の呼び出しは `DeviceMismatch`、`clear_buffer` の記録は `Ok(())`、続く写しは `Unsupported` |
| `an_own_target_reports_copy_target_to_buffer_as_unsupported` | 拒否を起こしていない device で、自 device の描画先 | `Unsupported` |

## 完了の条件の確かめ（3/3）

基準は main のコミット `388b259e`。1/3 と 2/3 が足したものを、件数と名前で示す。device の要る試験はこの確かめでは流していない。

### squash

| 段 | PR | 短い SHA |
| -- | -- | -------- |
| 1/3 | #21989 | `fd4c8980` |
| 2/3 | #22727 | `388b259e` |

### 試験の名前の件数

5 本を `git grep -cwE 'fn <名前>' 388b259e -- crates` で 1 本ずつ引くと、どれも 1 件。置き場はどれも `crates/contract/tests/backend_metal_foreign_target.rs`。

- 1/3（3 本）: `a_foreign_color_target_rejects_the_recording_and_draw_reports_a_device_mismatch`・`a_foreign_color_or_depth_target_rejects_create_render_encoder_with_depth`・`a_rejected_target_leaves_the_own_device_usable`
- 2/3（2 本）: `a_foreign_target_rejects_copy_target_to_buffer_and_the_encoder_stays_usable`・`an_own_target_reports_copy_target_to_buffer_as_unsupported`

### 試験の件数

コマンドは `cargo test -p fandhe-silicon-contract --features backend-metal,graphics --test backend_metal_foreign_target`。

- Linux で流した結果: `test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out`
- macOS は下の CI の run の job `make verify + build-profiles (macos-latest)` のログから引いた値。`make verify` と `make build-profiles` のどちらでも 5 本の名前が `ignored` で並び、`test result: ok. 0 passed; 0 failed; 5 ignored; 0 measured; 0 filtered out`

### `#[ignore]` の数

`git show <短い SHA> | grep -cE '^\+\s*#\[ignore'` は `fd4c8980` が 3、`388b259e` が 2。取り除いた行はどちらも 0。この段の増減は 0。理由の字句は 5 本とも同じ。

### 安全でないブロックの増減と依存の差

| squash | 安全でないブロックの増減（`crates/` の行） | 依存の差 |
| ------ | ------------------------------------------ | -------- |
| `fd4c8980` | 0 | `crates/contract/Cargo.toml` の `[[test]]` の登録（4 行）だけ |
| `388b259e` | 0 | なし |

- 安全でないブロック: `git diff -U0 <短い SHA>^ <短い SHA> -- crates` の足し引きの行に、該当のキーワードを含む行が無い
- 依存: `git diff --stat <短い SHA>^ <短い SHA> -- Cargo.toml Cargo.lock crates/contract/Cargo.toml deps-approved.toml` で引く。`fd4c8980` は `[dependencies]`・`[features]`・`Cargo.lock` の差が無い

### CI の run

- run 番号: `50946855150`（`ci.yml`、event は push、branch は main）
- headSha: `388b259e6ebfd951eefc5681aa773193650e10fc`
- conclusion: `success`
- 確かめ: `gh run view 50946855150 --json conclusion,headSha,jobs`。`ci-complete`・`make verify + build-profiles (macos-latest)`・`hook script tests (macos-latest)`・`make deny`・`make check`・`make verify`・wasm32 の job・hook script tests (ubuntu) はどれも `success`。PR の題の job は `skipped`
