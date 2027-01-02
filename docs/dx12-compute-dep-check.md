# DX12 の compute の組の依存グラフの検査（TASK-234）

`scripts/profile-dep-graph-check.sh` が数える組のうち、DX12 の compute の 2 組と、D3D12・DXC の crate 名の判定を説明する。
検査の使い方・引数・出力の行・終了コードは [profile-dep-graph-check](profile-dep-graph-check.md) と同じ。

## 2 つの組

| 組 | feature（`--no-default-features`） | 許す SDK・ローダ |
| -- | ---------------------------------- | ---------------- |
| `compute-only-dx12` | `contract-core,cpu-isa,cpu-ops,backend-dx12-compute` | 無し |
| `compute-dx12-graphics-vulkan` | `contract-core,cpu-isa,cpu-ops,backend-dx12-compute,backend-vulkan,graphics` | `ash`・`libloading` |

- 2 組は Windows の target（定数 `DX12_TARGET`）で `cargo tree` を流す。ほかの組と比較基準は `--target all`（定数 `TARGET`）
- `cargo tree` の target に指定するだけなので、その target の標準ライブラリを導入していなくても流れる

## 判定の名前

値はスクリプトの「数え方の定義」ブロックにだけ置く。

| 定数 | 内容 | 当たる組 |
| ---- | ---- | -------- |
| `DX12_NAMES` | D3D12・DXC の crate 名 | 全部の組 |
| `WGPU_NAMES` | wgpu 系の crate 名（`dep-graph-wgpu-check.sh` の `NARROW_NAMES` と同じ値） | DX12 の compute の 2 組だけ |

- 名前は完全一致で比べる（小文字にし、`_` を `-` にそろえる）
- 完全一致なので、`windows-link`・`windows-sys` は数えない
- 今の依存グラフに D3D12・DXC の crate は無い。検出できることは、回帰テストの合成 tree と一時 workspace で示す

## 回帰テスト

`make test-profile-dep-graph-check`（`scripts/test-profile-dep-graph-check.sh`）。

| 確かめること | テスト名 |
| ------------ | -------- |
| 名前ごとの判定と許可（全部の組） | `matrix_<組>_<名前>` |
| `windows-link`・`windows-sys` を数えない／表記の揺れは数える | `dx12_windows_link_not_judged_<組>`・`dx12_names_folded_<組>` |
| wgpu 系の一覧が `NARROW_NAMES` と同じ | `dx12_wgpu_names_match_narrow_names` |
| 2 組の `cargo tree` の引数 | `fake_tree_args_compute_only_dx12`・`fake_tree_args_dx12_graphics_vulkan` |
| 一時 workspace の実物の `cargo tree` | `real_dx12_linux_only_not_counted`・`real_dx12_windows_behind_vulkan`・`real_dx12_wgpu`・`real_dx12_windows_link_allowed` |

## 確かめ方

```bash
make profile-dep-graph-check
make test-profile-dep-graph-check
make test-profile-dep-graph-positive-control
grep -n -E 'DX12_TARGET|DX12_NAMES|WGPU_NAMES' scripts/profile-dep-graph-check.sh
```

## 完了の条件の確かめ（TASK-234 の 6/6）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `766d5e36271c240c1a7a6f3262734e4061a9b98a`。手元の確かめは、このコミットの作業木で、Linux で流した。

| 段 | PR | squash |
| -- | -- | ------ |
| 2/6 | #23799 | `33e44c21` |
| 4/6 | #23804 | `e89a78bb` |

1/6・3/6・5/6 の PR は無い。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードはどれも 0 |
| (2) | モジュールの条件（[dx12-compute-check](dx12-compute-check.md) の表） | `make gl-target-check`（出力 (2)）と `make test-gl-target-check` | 13 行すべて `result=ok`。回帰テストは 72 passed, 0 failed |
| (3) | Windows の clippy の 3 組目 | `make gl-windows-clippy` と `make test-gl-windows-clippy` | `gl-windows-clippy: passed`。回帰テストは 17 passed, 0 failed |
| (4) | `enabled_backends()` が DX12 の compute を数えない | 出力 (3) | `dx12_compute_is_never_enabled`・`dx12_compute_is_not_counted` はどちらも ok |
| (5) | 依存グラフの 2 組 | `make profile-dep-graph-check`（出力 (4)） | 2 組とも `judged_total=0` |
| (6) | 依存グラフの回帰テストと陽性対照 | 上の「回帰テスト」の表の名前を `make test-profile-dep-graph-check` の `ok:` の行と照らす。集計は出力 (5) | 表の試験はすべて ok。失敗は 0 |
| (7) | 依存・CI の設定・unsafe | 2 つの squash の親との差（出力 (6)） | `*.lock`・`deps-approved.toml`・`deny.toml`・`.github` の差は無い。`Cargo.toml` のコメント以外の行の差は無い。`unsafe` を含む行の増減は無い |
| (8) | 全体の検査 | `make check`・`make deny`・`make deps-check` | 終了コードはどれも 0 |
| (9) | CI | 下の「CI」 | 下のとおり |

Windows の target で確かめたのは型検査と clippy だけで、Windows でのリンクと実行の結果はこの頁に無い。
(4) の 2 本は Linux で流したもので、そこにはこのモジュールが無い。
今の依存グラフに D3D12・DXC の crate は無く、(5) は全部の組で 0 件を求めるので、DX12 の組にだけ載った場合も違反になる。

出力 (1):

```text
$ for c in 33e44c21 e89a78bb; do git merge-base --is-ancestor $c 766d5e36; echo "$c exit=$?"; done
33e44c21 exit=0
e89a78bb exit=0
```

出力 (2)（DX12 の 3 行と最後の行）:

```text
$ make gl-target-check
record: probe=linux_dx12_compute target=x86_64-unknown-linux-gnu features=backend-dx12-compute path=backend_dx12_compute expect=fail code=E0432 result=ok
record: probe=windows_dx12_compute target=x86_64-pc-windows-msvc features=backend-dx12-compute path=backend_dx12_compute expect=pass code=- result=ok
record: probe=windows_dx12_compute_off target=x86_64-pc-windows-msvc features=contract-core path=backend_dx12_compute expect=fail code=E0432 result=ok
gl-target-check: all probes passed
```

出力 (3)（該当の試験の行と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-contract --no-default-features --features contract-core,cpu-isa,cpu-ops,backend-dx12-compute --lib --test build_backends
test build_backends::tests::dx12_compute_is_never_enabled ... ok
test result: ok. 82 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test dx12_compute_is_not_counted ... ok
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (4)（DX12 の 2 組の `record:` の行と最後の行）:

```text
$ make profile-dep-graph-check
record: commit=766d5e36271c240c1a7a6f3262734e4061a9b98a profile=compute-only-dx12 crates_total=2 judged_total=0
record: commit=766d5e36271c240c1a7a6f3262734e4061a9b98a profile=compute-dx12-graphics-vulkan crates_total=5 judged_total=0
ok: 6 profile(s) checked, no judged crates (judged=0)
```

出力 (5)（集計の行）:

```text
$ make test-profile-dep-graph-check
passed: 383, failed: 0
$ make test-profile-dep-graph-positive-control
passed: 25, failed: 0
$ make profile-dep-graph-positive-control
ok: positive control detected the added crate in every profile (fandhe-silicon-core)
```

出力 (6):

```text
$ for c in 33e44c21 e89a78bb; do echo "$c $(git diff --name-only $c^ $c -- '*.lock' deps-approved.toml deny.toml .github | wc -l)"; done
33e44c21 0
e89a78bb 0
$ for c in 33e44c21 e89a78bb; do echo "$c $(git diff -U0 $c^ $c -- '*Cargo.toml' | grep -E '^[+-]' | grep -v -E '^(\+\+\+|---)|^[+-]#' | wc -l)"; done
33e44c21 0
e89a78bb 0
$ for c in 33e44c21 e89a78bb; do echo "$c $(git diff -U0 $c^ $c -- crates scripts | grep -E '^[+-]' | grep -v -E '^(\+\+\+|---) ' | grep -c unsafe)"; done
33e44c21 0
e89a78bb 0
```

CI（`ci.yml`）:

- 2/6 の squash `33e44c21` の main の push の run `53268158403` は success。`make verify` のジョブのログに、出力 (2) の DX12 の 3 行、`test-gl-target-check: 72 passed, 0 failed`、3 組目の clippy のコマンド、`gl-windows-clippy: passed`、`test-gl-windows-clippy: 17 passed, 0 failed` がある
- `e89a78bb` の main の push の run `53273757795` は cancelled。時点のコミットの main の push の run `53274291941` は、この節を書いた時点で pending
- PR #23804 の run `53272220545`（PR の CI）は success。`make deny` のジョブのログの DX12 の 2 組の `record:` の行は `crates_total` が 2 と 5、`judged_total=0`。この行の `commit=c2b67d3f` は PR の merge ref で、squash `e89a78bb` とは tree が違う
- `make test-profile-dep-graph-check` と `make test-profile-dep-graph-positive-control` は `ci.yml` では流れないので、根拠は手元の出力 (5) だけ

## 関連

- [profile-dep-graph-check](profile-dep-graph-check.md)
- [dx12-compute-check](dx12-compute-check.md)
