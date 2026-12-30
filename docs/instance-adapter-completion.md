# instance と adapter の完了の条件の確かめ（TASK-2967）

型と trait の説明は [instance-adapter](instance-adapter.md) にある。下の節は、その頁から原文のまま移した。

## 完了の条件の確かめ（8/8）

この節は 7/8 のマージ時点の記録。今の形は「背後実装を束ねる instance の作成（4/8）」の節。

private spec 側の記録に従う（ポインタのみ）。
時点のコミットは `67278dfd14bbb7f9f8b6ad68ea4a431dda372df3`。手元の確かめは、このコミットそのままの作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 1/8〜7/8 の squash と PR | 各 squash に `git merge-base --is-ancestor <squash> <時点のコミット>` | 7 件とも終了コード 0（下の表） |
| 2 | 一部の失敗・全部の失敗・名指しの失敗・並びの試験 | 下の表の名前と、下のコマンドの出力を照らす | 表の名前がすべて `ok` |
| 3 | 実物のビルドの `BundledInstance::new` の戻り値 | 公開の試験 `default_descriptor_follows_the_build_set` | 下の記述のとおり |
| 4 | 品質ゲート | 各コマンドの終了コード | すべて 0（下の表） |
| 5 | 7/8 を含む main の push の CI | `gh run view 51423848061 --json status,conclusion,headSha,event,headBranch` | `completed`・`success`・`push`・`main`。headSha は 7/8 の squash と同じ |

| 段 | squash | PR |
| -- | ------ | -- |
| 1/8 | `c144a14c` | #22931 |
| 2/8 | `12841369` | #22937 |
| 3/8 | `1566333b` | #22944 |
| 4/8 | `0de3df46` | #22946 |
| 5/8 | `bbc33a51` | #22953 |
| 6/8 | `12df555a` | #22954 |
| 7/8 | `67278dfd` | #22956 |

場合と試験の対応。試験は `crates/contract/src/instance/tests.rs` にあり、「公開」は `crates/contract/tests/bundled_instance.rs` にある。

| 場合 | 試験 |
| ---- | ---- |
| 一部の失敗 | `partial_failure_keeps_the_others_and_records_the_reason`・`backend_without_a_part_is_reported`・`partial_enumeration_failure_returns_the_rest_and_the_reason` |
| 全部の失敗 | `total_failure_reports_every_reason_in_order`・`total_enumeration_failure_reports_every_reason` |
| 名指しの失敗 | `named_backend_failure_reports_the_reason_and_builds_no_other_part`・`named_backend_outside_the_descriptor_is_rejected`・`named_backend_outside_the_build_is_rejected`・`named_backend_without_adapters_or_with_a_failed_listing_is_unavailable`。公開は `named_backend_outside_the_descriptor_is_invalid`・`named_backend_in_the_build_is_unavailable` |
| 並び | `parts_are_built_in_declaration_order`・`enumeration_follows_the_declaration_order_and_keeps_each_part_order` |

時点のコミットの `BundledInstance::new` は部品を 1 つも渡さない（`from_parts(descriptor, enabled_backends(), &[])`）。
記述子の `backends` とビルドの集合の積が空でなければ `DeviceUnavailable`、空なら `InvalidCombination` を返す。
公開の試験 `default_descriptor_follows_the_build_set` は、既定の feature では集合が空の側を通り、`backend-vulkan,backend-cuda` を付けた実行ではもう一方の側を通る。

試験を引き直すコマンドと結果は次のとおり。

| コマンド | 結果 |
| -------- | ---- |
| `cargo test -p fandhe-silicon-contract --features sync-request --lib instance::` | 38 passed・0 failed |
| `cargo test -p fandhe-silicon-contract --test bundled_instance` | 2 passed・0 failed |
| `cargo test -p fandhe-silicon-contract --features backend-vulkan,backend-cuda --test bundled_instance` | 4 passed・0 failed |

品質ゲートは次のとおりで、終了コードはすべて 0。

| コマンド | 出力の件数 |
| -------- | ---------- |
| `make verify` | 8175 passed・0 failed・679 ignored |
| `make build-profiles` | 29584 passed・0 failed・1503 ignored |
| `make doctest-error-code-check` | 2987 passed・0 failed |

件数を控えていないコマンドは次のとおり。

- `make check`・`make deny`・`make deps-check`・`make profile-test-count-check`
- `make public-api-check`・`make public-name-check`・`make public-api-webgpu-check`・`make public-api-sdk-check`
- `make wasm-backend-check`・`make wasm-verify`

次の 6 組は、`cargo clippy --all-targets -- -D warnings` と `cargo test` に各行の `-p` と `--features` を付けて流し、いずれも終了コード 0。

| package | feature の指定 | `cargo test` の件数 |
| ------- | -------------- | ------------------- |
| `fandhe-silicon-core` | なし | 2114 passed・0 failed |
| `fandhe-silicon-core` | `sync-request` | 2117 passed・0 failed |
| `fandhe-silicon-core` | `fault-injection` | 2278 passed・0 failed |
| `fandhe-silicon-contract` | なし | 228 passed・0 failed |
| `fandhe-silicon-contract` | `sync-request` | 246 passed・0 failed |
| `fandhe-silicon-contract` | `fault-injection` | 234 passed・0 failed |
