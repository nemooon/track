# Mac の更新を DMG から行い、Release のファイル名を版なしにそろえる（小さな変更）

## 目的

- Mac 用に DMG と zip の 2 つを配っているが、入れる人は DMG しか使わない。zip はアプリ内の更新（`self_update`）と Homebrew の cask のためだけにある。DMG から更新できれば zip は要らない
- Release のファイル名が、版付き（`Track_0.9.0.dmg`・`Track-0.9.0.zip`・`Track-0.9.0-setup.exe`）と版なし（`Track.dmg`）で混ざっている。どちらかにそろえたい

## 決めたこと（根本さんの判断）

- 0.9.1 から Mac の zip を載せない。0.9.0 の「アップデート」は zip を探すので失敗する。使っている人は 1〜2 人なので、手で DMG から入れ直してもらう（リリースノートに書く）
- ファイル名は版なしにそろえる。サイトと README の「最新をダウンロード」のリンク（`releases/latest/download/…`）がそのまま使える

## 案

- 案 A（採用）：更新で DMG を読み取り専用でマウントし、中の `Track.app` を写す。ハッシュの照合・署名と版の確かめ・入れ替えは今のまま
- 案 B：zip を更新用にだけ残す。ファイルは減らない。根本さんが zip をやめると決めたので見送り

## Release に載せるファイル（0.9.1 から）

| 今 | これから |
| --- | --- |
| `Track_<版>.dmg` と `Track.dmg`（同じもの） | `Track.dmg` |
| `Track-<版>.zip`（Mac） | なし |
| `Track-<版>-setup.exe` | `Track-setup.exe` |
| `Track-<版>-windows-x64.zip` | なし（私の提案。下を参照） |

DMG の中のボリューム名は今のまま `Track <版>`（開けば版が分かる）。

## 作り方

- `track-core/src/update.rs`
  - `zip_name`・`zip_digest`・`zip_url`・`download_zip`・`zip_download_path` を DMG 用に置き換える（名前は `Track.dmg`、URL は `releases/download/v<版>/Track.dmg`、一時ファイルは今と同じくプロセスごとの名前）
  - `installer_url` を `Track-setup.exe` に。`installer_download_path` は手元の一時ファイルなので版付きのままでよい
- `track-core/src/self_update.rs` の `unpack`
  - ハッシュを照らす（今と同じ）
  - `hdiutil attach -nobrowse -readonly -noautoopen -mountpoint <.Track-update の中の mnt>` でマウントし、`ditto <mnt>/Track.app <.Track-update>/Track.app` で写し、必ず `hdiutil detach` する（失敗したら `-force` でもう一度）
  - そのあとの `check_bundle` は今のまま
  - 起動時の片付け（`clean_up`）と準備の始め（`clear_staging`）で、マウントが残っていたら外してから消す（途中で落ちた場合）
- `scripts/package.sh`：DMG を `target/package/Track.dmg` に作る
- `scripts/package-windows.ps1`：インストーラーを `Track-setup.exe` に。Windows の zip は作らない
- `.github/workflows/windows-release.yml`：artifact に置くのは `Track-setup.exe` だけ（artifact の名前は `windows-<版>` のまま）
- `scripts/release.sh`：Mac の zip を作らない。`Track.dmg` と `Track-setup.exe` の 2 つを公開する
- Homebrew の cask（zip を指している）の自動更新をやめる。前の設計の Task 9 をここで行う：`bump-cask.yml` と `packaging/homebrew/` を消し、説明から cask の話を消す。トークン `TAP_GITHUB_TOKEN` の削除と、tap の cask への廃止の印は根本さんが手で行う
- README・サイト・`DEVELOPMENT.md`・`CLAUDE.md`：ファイル名、Homebrew の案内、Windows の zip の案内を直す。Windows 版は「配布準備中」のまま（0.9.1 を公開したあとに外す）

## 私の判断

- **Windows の zip もやめる**。Mac で DMG だけにするのと同じ理由。zip で入れた Windows 版はアプリの中で更新できず、インストーラーで入れたほうが更新できる。Windows 版はまだ誰にも配っていないので、困る人はいない。残したいなら言ってください
- マウント先は `/Volumes` ではなく `.Track-update/` の中にする。片付けの場所が今と同じになり、別の Track と取り違えない
- 更新の窓にある「zip から入れた Track は…」（Windows 用の案内）の文から zip の名前を消す

## しないこと

- 0.9.0 の人のための特別な仕組み（手で入れ直してもらう）
- Mac の配布物の署名

## 確かめ方

- `cargo test --workspace`、clippy（2 通り）
- `self_update` のテストで、小さな `Track.app` を入れた DMG を `hdiutil create` で作り、`prepare` が `.Track-update/Track.app` を置いてマウントを残さないこと、ハッシュ違いで止まること
- `docs/DEVELOPMENT.md` の「アプリからの更新を手元で試す」の手順（zip を DMG に読み替え）で、パッケージ版の更新を通しで試す
- `scripts/release.sh --dry-run` で、`Track.dmg` と `Track-setup.exe` の 2 つがそろうこと
