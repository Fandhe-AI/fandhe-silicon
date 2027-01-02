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

## 関連

- [profile-dep-graph-check](profile-dep-graph-check.md)
- [dx12-compute-check](dx12-compute-check.md)
