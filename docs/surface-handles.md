# 表示先の作成元と表示先の型（TASK-654）

## 記録の所在

private spec 側の記録に従う（ポインタのみ。TASK-654）。

## 所在

どれも `fandhe-silicon-contract` の feature `graphics` の裏で、`#![forbid(unsafe_code)]` を持つ。

| module | 持つもの |
| ------ | -------- |
| `crates/contract/src/surface_handles.rs` | `RawWindow`・`RawDisplay`・`WindowHandle<'a>`・`DisplayHandle<'a>` |
| `crates/contract/src/surface.rs` | `HasWindowHandle`・`HasDisplayHandle`・`SurfaceSource<'w>`・`Surface<'w>` |
| `crates/contract/src/surface/operations.rs` | `Surface` の能力の問合せ・設定・取得・手放し |

表示先を作る操作は `crates/contract/src/instance.rs` の `BundledInstance::create_surface`（`contract-core` と `graphics` の裏）。下位の表示先を作る部品の口は `instance/part.rs` の `SurfacePart`。

借りたハンドルを作る口は無い。そのため crate の外でハンドルを取り出す trait を実装しても `Ok` を返せない。

## 型の関係

| 型 | 中身 |
| -- | ---- |
| `RawWindow` | `AppKit { ns_view }`・`Wayland { surface }`。番地は null も入る。`#[non_exhaustive]` |
| `RawDisplay` | `AppKit`（値なし）・`Wayland { display }`。`#[non_exhaustive]` |
| `WindowHandle<'a>`・`DisplayHandle<'a>` | 生の値と寿命。欄は非公開で、読む口は `raw()`。`Send`・`Sync` を持たない |
| `HasWindowHandle`・`HasDisplayHandle` | `&self` を借りる間のハンドルを `Result<_, ContractError>` で返す |
| `SurfaceSource<'w>` | ウィンドウと、あればディスプレイ。`Send`・`Sync` を持つ |
| `Surface<'w>` | 下位の表示先・作成元・instance。複製できない。`Send`・`Sync` を持つ |

生の値とハンドルの `Debug` は番地を出さない。`SurfaceSource` と `Surface` の `Debug` は中身を出さない。

作成元の組み立ては次の 3 つで、受ける値は `Send` と `Sync` を持つ型に限る。

| 組み立て | ウィンドウ | ディスプレイ |
| -------- | ---------- | ------------ |
| `from_window` | 借りる | 持たない |
| `from_display_and_window` | 借りる | 借りる |
| `from_window_without_display` | 受け取って持つ | 持たない |

## 表示先を作る操作

`BundledInstance::create_surface(source)` は `Surface` を返す。device の操作に入口は無い。

| 順 | 行うこと | 外れたとき |
| -- | -------- | ---------- |
| 1 | 束ねた部品に、表示先を作れるものがある | `Unsupported { op: "create_surface", backend: 束ねた順の先頭 }`。ハンドルを取り出さない |
| 2 | 作成元の照らし（下の「誤りの値」）を 1 回だけ行う。instance の側のディスプレイは渡さない | `InvalidArgument`。部品を呼ばない |
| 3 | 束ねた順に、部品ごとに下位の表示先を作る。部品には 2 で得た生の値を渡す | 下の段落 |

1 つでも作れれば `Ok` を返し、作れなかった背後実装（表示先を作れない部品を含む。理由は `Unsupported`）と理由は `Surface::backend_errors` で束ねた順に読める。1 つも作れないときは、束ねた順で最初の `Unsupported` でない失敗を返し、無ければ最初の `Unsupported` を返す。部品の失敗の値はそのまま返る。instance を作る時点の失敗は `BundledInstance` の `backend_errors` の側で、`Surface` には載らない。

この crate の背後実装の部品は、どれも表示先を作る口を持たない。`new` で作った instance の `create_surface` は `Unsupported` を返す。

## 表示先の操作

照らしの順と状態の移り変わりは `Surface` が持ち、下位の呼び出しと資源は背後実装ごとの下位の表示先が持つ（文書に出さない `__BackendSurface`）。この crate の背後実装は下位の表示先を持たないので、以下は模擬の下位の表示先で確かめる。下位の表示先が操作を持たないときは `UnsupportedExtensionDefault` を返す。

| 操作 | 返し | 動き |
| ---- | ---- | ---- |
| `get_capabilities(device)` | `Result<SurfaceCapabilities, _>` | 表示モードと合成の方式の一覧は、下位が報告した具体の値に解決できる `Auto` の値を足したもの |
| `get_default_config(device, width, height)` | `Result<SurfaceConfiguration, _>` | 能力から作る。大きさは照らさない |
| `configure(device, config)` | `Result<(), _>` | 能力と照らし、`Auto` の値を解決し、遅延の回数を下位の範囲に丸めてから下位を設定する |
| `get_configuration()` | `Option<SurfaceConfiguration>` | 解決した値。未設定は `None`。下位を呼ばない |
| `get_current_texture()` | `Result<CurrentSurfaceTexture<SurfaceTexture>, _>` | 下の「取得と手放し」 |
| `discard_texture(texture)` | なし | この表示先の今の取得の値だけを手放す |

### device の失敗の値

`get_capabilities`・`get_default_config`・`configure` は、上の行から順に照らす。

| device | 返し |
| ------ | ---- |
| 下位の表示先が無い背後実装のもの | `Unsupported` |
| ロストしている | `DeviceLost` |
| 別の instance のもの（下位の表示先が判定する） | `InvalidArgument` |

### 設定の失敗の値

下位の設定を呼ばず、前の設定を残すもの（上の行から順に照らす。能力に無い値どうしの順は約束しない）。

| 原因 | 返し |
| ---- | ---- |
| device の失敗（上の表） | 上の表の値 |
| 下位の設定を前に呼んだ device と違う device | `Unsupported` |
| 取得したテクスチャの値が残っている | `InvalidArgument` |
| 幅か高さが 0、または device の `max_texture_size` を超える（ちょうどは通す） | `InvalidArgument` |
| 形式・色空間・用途・`view_formats`・表示モード・合成の方式が能力に無い | `InvalidArgument` |

下位の失敗の後は未設定になる。能力の読み取りと下位の設定の失敗は値のまま返し、遅延の回数の範囲が空（下限が上限を超える）なら `BackendFailure` を返す。

### 取得と手放し

- `get_current_texture` の `Err` は、未設定の `InvalidArgument` と、設定した device の `DeviceLost` だけ。7 つの状態は `Ok` で返し、テクスチャを持つのは `Success` と `Suboptimal` だけ。テクスチャを持たない結果は設定を変えない
- 取得したテクスチャの値が残っている間の取得は `Ok(Validation)`、設定は `InvalidArgument` で、どちらも下位を呼ばない
- 値を落とすと、次の取得か設定の中で手放す。断られる設定は手放さない
- `std::mem::forget` した値は落ちないので取得中のまま残り、その表示先の取得は `Validation`、設定は `InvalidArgument` を返し続ける
- `discard_texture` は、表示先の枠・取得の番号・世代・device の識別子と、値が持つ印そのものを自分の表と照らす。別の表示先の値、同じ番号で組み立てた別の値、手放し済みの値は下位を呼ばない
- 下位の表示先には、取得のときに表示先の枠の識別子と取得の番号を渡す
- `Surface` が落ちるときは、手放していない取得があれば、下位の表示先を落とす前に手放す。値が残っていても手放す
- 印を外から立てても、手放すのは 1 回だけ。背後実装は、テクスチャを使う操作で印を信じず、枠の識別子と取得の番号を自分の表と照らす

## 誤りの値

作成元の照らしは、背後実装向けの口（文書に出さない `__resolve`）が行う。取り出しの口を 1 回ずつだけ呼び、instance の側のディスプレイも受けて照らし、照らした生の値を返す。誤りはすべて `ContractError::InvalidArgument` で、上の行から順に照らす。

| 順 | 原因 | 文（`surface source: ` の後） |
| -- | ---- | ----------------------------- |
| 1 | ウィンドウを取り出せない | `failed to get the window handle: <元の誤り>` |
| 1 | ディスプレイを取り出せない | `failed to get the display handle: <元の誤り>` |
| 2 | ウィンドウが null | `the window handle is null` |
| 2 | 作成元の側のディスプレイが null | `the display handle of the source is null` |
| 2 | instance の側のディスプレイが null | `the display handle of the instance is null` |
| 3 | Wayland のウィンドウで、どちらの側にもディスプレイが無い | `the window needs a display handle, but neither the source nor the instance has one` |
| 4 | 両方の側にあって値が違う | `the display handles of the source and the instance differ` |
| 5 | ウィンドウとディスプレイの種類が合わない | `the window handle and the display handle are for different window systems` |

AppKit のウィンドウは、ディスプレイが無くてよい。

## 落ちる順

`Surface` が落ちるときは、下位の表示先（束ねた順）、作成元（受け取って持つウィンドウを含む）、instance の順に落ちる。欄の並びがこの順を決める。手放していない取得があれば、下位の表示先を落とす前に手放す。借りたウィンドウは、作成元や表示先より先に手放せない。`Surface` は instance の中身を共有所有で持つので、`BundledInstance` の値を先に落としても部品は残る。

## 対応するテスト

| 見るもの | 置き場 |
| -------- | ------ |
| ハンドルの値、`Debug`、3 つの組み立ての照らし、ディスプレイの取り出しの失敗 | `surface_handles.rs` の `mod tests` |
| 原因ごとの誤りの文と順、通る組、ウィンドウの取り出しの失敗、落ちる順、`Send`・`Sync` | `surface.rs` の `mod tests` |
| ハンドルを組み立てられないこと（`E0451`） | `surface_handles.rs` の doctest |
| 表示先を作る操作の順・失敗の値・部品の共有所有・落ちる順 | `instance/tests.rs` の `mod surfaces` |
| 取り出しが `Ok` の作成元での取り出しの回数、部品が受ける生の値、照らしで拒むときに部品を呼ばないこと | `surface_handles.rs` の `mod tests` の `mod create_surface` |
| 表示先の操作の順・失敗の値・下位の呼び出し・状態の移り変わり | `surface/operations/tests.rs` |
| 借りたウィンドウを先に手放せないこと（`E0505`）、受ける値の制限（`E0277`）、複製できないこと（`E0599`） | `surface.rs` の doctest |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --no-default-features --features graphics
cargo test -p fandhe-silicon-contract --no-default-features --features contract-core,graphics --lib
make doctest-error-code-check
```
