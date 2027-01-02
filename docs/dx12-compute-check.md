# DX12 の compute に関する点検の記録（TASK-236）の所在と本リポの現状

TASK-236（親 Issue #461）の点検の記録の所在と、本リポのコードで確かめられる現状を案内する。
spec の本文・点検の結果は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

- 点検の記録の正は private spec 側にある（ポインタ: `docs/spec/05-tasks.md` の TASK-236）
- 本リポには点検の記録・結果を置かない（[契約の文書の分担](contract/README.md)）

## 本リポの現状

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| feature | `backend-dx12-compute` は `contract-core` と `sync-request` を有効にする。`default` には入っていない | `grep -n -E "^default|dx12" crates/contract/Cargo.toml` |
| モジュール | `crates/contract/src/backend_dx12_compute.rs`。feature かつ Windows の target でだけコンパイルする | `grep -n -B1 'pub mod backend_dx12_compute' crates/contract/src/lib.rs`、`make gl-target-check` |
| 公開面 | `backend_dx12_compute` は公開の項目を持たない | `cat crates/contract/src/backend_dx12_compute.rs` |
| 数え方 | `enabled_backends()` は DX12 の compute を数えない | `cargo test -p fandhe-silicon-contract --test build_backends dx12_compute_is_not_counted` |
| Windows の clippy | `scripts/gl-windows-clippy.sh` の 3 組目が契約の crate の `backend-dx12-compute` を含む組を流す | `make gl-windows-clippy` |
| build-profiles | `scripts/build-profiles.sh` の `NATIVE_SETS` と `WASM_SETS` に `contract-core,cpu-isa,cpu-ops,backend-dx12-compute` が 1 行ずつある | `grep -n -i dx12 scripts/build-profiles.sh` |
| 依存グラフ | DX12 の compute の 2 組を Windows の target で数える（[dx12-compute-dep-check](dx12-compute-dep-check.md)） | `make profile-dep-graph-check` |

## 本リポでの反映の方針

- DX12 の compute の背後実装を足すかどうかは spec 側の決定に従い、本リポの側では決めない
- 足す場合は、受け持つタスクの PR で feature・モジュール・契約の文書を実装と公開テストとともに入れる（[procedure](contract/procedure.md)）

## 関連

- [spec-confidentiality](../.claude/rules/spec-confidentiality.md)
- [implementation-scope](implementation-scope.md)
- [dx12-compute-dep-check](dx12-compute-dep-check.md)
