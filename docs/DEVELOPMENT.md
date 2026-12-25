# Track の開発

利用者向けの説明はリポジトリ直下の `README.md`。ここは作る人向け。

稼働を記録する macOS アプリ。GPUI（Zed の Rust UI フレームワーク）で作っている。サーバーを持たず、
アプリと CLI が共通の `track-core` で SQLite を直接読み書きする。
設計: `docs/superpowers/specs/2026-11-12-gpui-native-design.md`

以前の Tauri 版（Vite + React + Bun）は `tauri` ブランチとタグ `v0.7.4` に残っている。作り直しの経緯と計測は `NOTES.md`。

## 構成

- `crates/track-core` — DB・集計・AI 登録・`prepare`・会話からの候補（`candidates/`）・AI 生成プロバイダ・連携のインストール
- `crates/track-cli` — `track-cli`（`src/cli/index.ts` と同じサブコマンドと JSON）
- `crates/track-app` — GPUI アプリ（`track-gpui`）

## 必要なもの

- Rust 1.100.1（`rust-toolchain.toml` で固定。rustup が自動で入れる）
- Xcode 本体は不要（`runtime_shaders` でシェーダーを実行時にコンパイルする）
- `sqlite3` と `python3`（`prepare-db.sh` が使う。macOS の Command Line Tools に含まれる）
- Bun や API サーバーは不要

## 起動

開発版はコピーした DB（`$HOME/.track-gpui`）だけを扱う。アプリも CLI も、ほかの場所を指定するとエラーで止まる。

```bash
scripts/prepare-db.sh                 # ~/.track-gpui に DB と config.json をコピー（--force で作り直し）
cargo build --workspace               # アプリと track-cli を同じフォルダにビルド
TRACK_DATA_DIR="$HOME/.track-gpui" cargo run
```

`TRACK_DATA_DIR=~/...` と書くと zsh では `env` の引数の `~` が展開されない。必ず `$HOME` を使う。

### Windows

Windows では本物のデータが `%APPDATA%\Track`、開発用のコピーが `%APPDATA%\Track-gpui` になる（`track-core/src/guard.rs`）。
`scripts/prepare-db.sh` は macOS 向けなので、コピー DB は手で作る。PowerShell で起動する。

```powershell
cargo build --workspace
$env:TRACK_DATA_DIR="$env:APPDATA\Track-gpui"; cargo run
```

ビルドには Visual Studio の C++ ビルドツール（MSVC）が要る。リリースビルドはコンソール窓を出さない（`windows_subsystem = "windows"`）。

アプリは起動時に `~/.track-gpui/runtime.json` へ `cliPath`（アプリと同じフォルダの `track-cli`）を書く。
CLI はアプリを起動していなくても使えるので、終了時にも消さない。
別の接続（CLI や AI）が DB に書き込むと、アプリは 1 秒以内に検知して表示を読み直す。

## パッケージとリリース

```bash
scripts/package.sh    # target/package/Track.app と Track.dmg を作る（その場の署名。DMG のボリューム名は「Track <版>」）
```

リリースは GitHub Actions（`.github/workflows/release.yml`）が下書きまで作り、公開だけを人がする。Mac での作業は要らない。

1. 版を上げる PR を出す（`Cargo.toml`・`Cargo.lock`・この文書の版の番号と、リリースノート `docs/releases/<版>.md`）。PR では Mac 版だけを作って中身を確かめ、`Track.dmg` を artifact（`mac-<版>`、7 日）に残す
2. `main` に入ると、タグ `v<版>` がまだなければ Mac 版と Windows 版を作り、両方そろったら Release の下書きに `Track.dmg` と `Track-setup.exe` を載せる（ファイル名はどの版も同じ）。どちらかが失敗したら下書きは作らない。リリースノートの最後に README への案内を足す
3. 下書きの `Track.dmg` を開いてウインドウの見た目とアプリを確かめ、下書きの編集画面で「Publish release」を押す。公開した Release はファイルもタグも変えられない

- 下書きを作り直すとき：下書きを消してから、Actions の「リリースの下書き」を `main` で動かす（Run workflow）。下書きが残っているあいだは、新しいコミットが入っても差し替えずに失敗で知らせる
- Release に書き込めるのは下書きを作るジョブだけ。そこではビルドもリポジトリのスクリプトも動かさない
- GitHub で作れないときの予備：Mac で `scripts/release.sh docs/releases/<版>.md`（Windows 版を Actions で作らせ、2 つを 1 回で公開する）。`--dry-run` は公開の手前まで。下書きがあると止まるので、先に消す

- 版は `Cargo.toml` の `[workspace.package] version`（今は `0.10.0`）。名前と ID は Tauri 版と同じ `Track` / `com.nemooon.track` で、置き換えて使う
- `track-core` の `real-data` を付けてビルドするので、開発用ガードが外れて本物の `~/.track` を開く。普段のビルドとテストは付けないので、コピー DB しか触れない
- DMG を開いたときのウインドウは、背景（`packaging/dmg/background.png` と `@2x`）と、大きさ・アイコンの位置を書いた `.DS_Store`（`scripts/dmg-dsstore.py`）で決まる。`package.sh` がステージのフォルダに置いてから固めるので、Finder の操作や AppleScript は要らない。背景は `.DS_Store` の中でボリューム名を含むエイリアスで指すため、版ごとに作り直す。macOS 26.2 以降で背景が白くなるので、ブックマーク（`pBBk`）は書かない。背景を変えるときは `scripts/dmg-background.py` を直して `scripts/build-dmg-background.sh`
- `Contents/MacOS/` にアプリと `track-cli`、`Contents/Resources/` に Apple Intelligence ヘルパー（macOS 26 SDK が要る）とアイコン（`packaging/`）
- `Contents/Resources/THIRD_PARTY_LICENSES.html` に、同梱するクレートのライセンス文を入れる。`cargo-about` が `packaging/about.toml`（受け入れるライセンス）と `packaging/about.hbs`（ひな形。Lucide アイコンの分は手で載せている）から作る。先に `cargo install --locked cargo-about --features cli` が要る。受け入れていないライセンスの依存が増えると止まるので、中身を見てから `about.toml` に足す
- 初回起動で本物の DB に移行 0016（AI の操作履歴）・0017（休暇・直行直帰）が当たる。Tauri 版は知らない移行を無視するので、戻しても開ける
- 「スキルのインストール…」は本来の `track` の名前で入れる
- Mac のアップデート（`track-core/src/self_update.rs`）：「アップデート」でリリースの `Track.dmg` を一時フォルダにダウンロードし、リリースの JSON の `assets[].digest`（GitHub が出す SHA-256）と照らす。ハッシュが無いリリースはダウンロードしない。合えば `.Track-update/mnt` に `hdiutil attach -nobrowse -readonly` でマウントし、中の `Track.app` を `ditto` で `.Track-update/Track.app` に写して必ず外す（外れなければ `-force`）。署名（`codesign --verify --deep --strict`）・版・ID（`com.nemooon.track`）を確かめる（`download_and_prepare`）。「再起動」で今の `Track.app` を `.Track-update/old/Track.app`（別の名前のコピーならその名前）に、用意した新しいものを `Track.app` に名前を変えて（`swap`。コピーはしない）開き直す。次の起動で `.Track-update` を消す（`clean_up`。`main.rs` から。途中で落ちてマウントが残っていたら、先に外す）。途中で失敗したら今のアプリはそのまま。戻せなかった古いアプリは、次の準備か起動で元の場所へ戻し、元の場所が空のあいだは消さない。準備したプロセスは `.Track-update` を `flock` で終了まで押さえ、別の Track（`open -n` や同じフォルダの別名のコピー）はその間アップデートの準備も片付けもしない
- 自分で入れ替えられないとき（`self_update::blocked`）は、リリースのページと隔離属性を外すコマンドを案内する。パスワードは聞かない。`.app` から動いていない（開発版）、DMG の中（`/Volumes/`）や Gatekeeper の隔離コピー（`AppTranslocation`）から開いた（「アプリケーションフォルダに移してから…」）、`Track.app` のあるフォルダに書き込めない、の 3 つ

### アプリからの更新を手元で試す（Mac）

GitHub にリリースを出さずに、パッケージ版で通しで確かめられる。本物の `/Applications/Track.app` と `~/.track` は使わず、`/Applications/TrackSpike/` に置いたコピーを `~/.track-gpui` で開く。

1. `Cargo.toml` と `Cargo.lock` を控えてから、`Cargo.toml` の版を一時的に上げて（例 0.9.9）`scripts/package.sh` を回す。できた `Track.dmg` を別のフォルダに移す
2. 版を元に戻し（`Cargo.lock` も。`git status` で確かめる）、今の版で `package.sh` を回して `Track.app` を `/Applications/TrackSpike/` に置く
3. 同じフォルダに `latest.json` を置き、データの場所・問い合わせ先・ダウンロード元を `launchctl setenv` でログイン中のユーザー全体に付けてから起動する。「再起動」は Track を `open "<Track.app>"` で開き直し、起動したときの `open --env` は付かないことがある。`launchctl setenv` の値は `open`・Finder・Dock・「再起動」で開くアプリすべてが受け取るので、開き直したコピーもコピー DB とこのフォルダを使う。本物の Track が開いていても別に開くよう `open -n` を使う

```bash
DIR="$PWD/target/update-rig"; mkdir -p "$DIR"
mv target/package/Track.dmg "$DIR/Track.dmg"
shasum -a 256 "$DIR/Track.dmg"     # 前半の 16 進を latest.json の digest に使う
# 版を戻して package.sh を回したあと
mkdir -p /Applications/TrackSpike && ditto target/package/Track.app /Applications/TrackSpike/Track.app
launchctl setenv TRACK_DATA_DIR "$HOME/.track-gpui"
launchctl setenv TRACK_UPDATE_LATEST_URL "file://$DIR/latest.json"
launchctl setenv TRACK_UPDATE_DOWNLOAD_BASE "file://$DIR"
open -n /Applications/TrackSpike/Track.app
```

`latest.json`：

```json
{"tag_name":"v0.9.9","html_url":"https://github.com/nemooon/track/releases","body":"手元で試すためのリリース",
 "assets":[{"name":"Track.dmg","digest":"sha256:<shasum -a 256 の値>"}]}
```

`digest` は `sha256:` に続けて `shasum -a 256` が出す 16 進の部分だけを書く（ファイル名は入れない）。

- 値を付けているあいだは、Finder や Dock から開いた Track（本物も）もコピー DB（`~/.track-gpui`）とこのフォルダを使う。本物のデータには触れないが、取り違えないよう試し終わったらすぐ外す。途中でやめたときも必ず外す：

```bash
launchctl unsetenv TRACK_DATA_DIR; launchctl unsetenv TRACK_UPDATE_LATEST_URL; launchctl unsetenv TRACK_UPDATE_DOWNLOAD_BASE
launchctl getenv TRACK_DATA_DIR   # 何も出なければ外れている
```

- 値を付けているあいだは、本物の Track で「アップデート」を押さない（このフォルダの版に入れ替わってしまう）。そのあいだに開いたターミナルなどのアプリも `TRACK_DATA_DIR` を受け取るので、そこからの `track-cli` や AI のスキルはコピー DB を見る
- 値を付ける前から開いている本物の Track は、本物の `~/.track` のまま。ただし同じ ID の本物が動いていると、「再起動」で本物が前に出るだけでコピーが開かないことがある。試すあいだは本物を終了しておくと確かめやすい（開かなかったときは `open -n /Applications/TrackSpike/Track.app` で開き直す）
- 「アップデート」→「準備ができました」→「再起動」で入れ替わり、コピーがコピー DB で開き直す。開いたら「…」→「Track について」が新しい版なのを確かめる。ターミナルでも確かめる（起動したときに片付けるので `.Track-update` はもう無い）

```bash
plutil -extract CFBundleShortVersionString raw -o - /Applications/TrackSpike/Track.app/Contents/Info.plist   # 新しい版
ls -a /Applications/TrackSpike   # .Track-update が無い
hdiutil info | grep TrackSpike   # 何も出ない（マウントが残っていない）
```

- `digest` を 1 文字変えると「アップデートできませんでした」とハッシュが合わない旨が出て、アプリは元の版のまま
- 今の版の `target/package/Track.dmg` を開き、中の Track を `open -n "/Volumes/Track <今の版>/Track.app"` で起動すると、「アプリケーションフォルダに移してから…」の案内が出る
- 終わったら上の `launchctl unsetenv` で値を外し、`/Applications/TrackSpike` とそのフォルダを消す

### Windows

```powershell
powershell -ExecutionPolicy Bypass -File scripts/package-windows.ps1   # -SkipInstaller でインストーラーを作らない（入れる中身だけ）
```

- `target\package\` にインストーラー `Track-setup.exe`（`Track.exe`・`track-cli.exe`・ライセンス文を入れる。名前はどの版も同じ）を作る。署名はしない。zip は作らない
- インストーラーは Inno Setup 6（`winget install JRSoftware.InnoSetup`）の `packaging/windows/track.iss`。管理者の権限なしで `%LOCALAPPDATA%\Programs\Track` に入れ、ユーザーの PATH に足す。`AppId` は変えない（更新とアンインストールの目印）。日本語を含むので UTF-8（BOM 付き）で保存する
- exe のアイコンと版の情報は `packaging/windows/track.rc` を `crates/track-app/build.rs` が埋め込む（`embed-resource`。Windows SDK の `rc.exe` を使う）。アイコンは `scripts/build-ico.ps1` が `packaging/icon.icns` の 1024px の画像から時計だけを丸く切り出して `packaging/windows/icon.ico` を作る（macOS の暗いタイルは暗いタスクバーに溶けて、時計が小さく見えるため）
- `.github/workflows/release.yml` が `windows-release.yml` を呼び、そのコミットから作ったインストーラーを artifact（`windows-<版>`）で受け取って、Mac 版と一緒に下書きに載せる（公開した Release にはあとからファイルを足せない。Windows のアップデートは最新の Release の `Track-setup.exe` を取るので、公開した時点でそろっている必要がある）
- Windows のアップデート：インストーラーで入れた Track（隣に `unins000.exe` がある）は、「アップデート」でリリースの `Track-setup.exe` をダウンロードし、「再起動」でそれを `/SILENT /relaunch=1` で起動して終わる。インストーラーは Track を入れ替え、最後（`ssDone`）に開き直す。インストーラーで入れていないもの（以前の zip など）はインストーラーで入れ直すよう案内する

#### アプリからの更新を手元で試す

GitHub にリリースを出さずに、通しで確かめられる。

1. `Cargo.toml` の版を一時的に上げて（例 0.9.9）`scripts/package-windows.ps1` を回し、できた `Track-setup.exe` を別のフォルダに移す。版は元に戻す（`Cargo.lock` も）
2. 今の版で `package-windows.ps1` を回してインストールする
3. 同じフォルダに `latest.json`（`{"tag_name":"v0.9.9","html_url":"…","body":"…"}`）を置き、問い合わせ先とダウンロード元をそのフォルダに向けて起動する

```powershell
$dir = 'file:///C:/path/to/folder'
$env:TRACK_UPDATE_LATEST_URL = "$dir/latest.json"; $env:TRACK_UPDATE_DOWNLOAD_BASE = $dir
$env:TRACK_DATA_DIR = "$env:APPDATA\Track-gpui"; & "$env:LOCALAPPDATA\Programs\Track\Track.exe"
```

`TRACK_UPDATE_LATEST_URL`・`TRACK_UPDATE_DOWNLOAD_BASE` はどのビルドでも効く（curl に渡す URL なので `file:///` も使える）。

## スキルのインストール（開発用）

メニューの「Track → スキルのインストール…（開発用）」（右上の縦3点メニューからも）で専用のウインドウが開く。Codex と Claude Code のそれぞれで、今の状態を見て、インストール・更新・アンインストールができる。
本物の `track` スキルを上書きしないよう、開発中は別名で入る。

- Codex: `~/.codex/skills/track-dev/`（`$track-dev` で呼ぶ）
- Claude Code: `~/.claude/commands/track-dev.md`（`/track-dev` で呼ぶ）

文面は `integrations/` のものを元に、`$HOME/.track-gpui/runtime.json` を読み、`TRACK_DATA_DIR="$HOME/.track-gpui"` を付けて CLI を呼ぶよう書き換えてある。
パッケージ版（`real-data`）では `ui/integrations_window.rs` の `DEV_NAMES` が外れ、本来の名前（`track`）で入る。

Windows では、インストール時に文面の bash を PowerShell に置き換える（`track-core/src/integrations.rs` の `powershell`）。Codex も Claude Code も Windows では PowerShell で動かせるため。

- CLI の場所は `plutil` の代わりに `(Get-Content -Raw "$env:APPDATA\Track\runtime.json" | ConvertFrom-Json).cliPath` で読む（開発版は `Track-gpui`）
- 呼び出しは `& $TRACK_CLI …`、長いコマンドの継続は行末のバッククォート
- Claude Code のコマンドの `allowed-tools` に `PowerShell` を足す

Windows には Apple Intelligence がないので、AI 生成は最初「未選択」で、設定で Codex かカスタムコマンドを選ぶまで動かない。

### AI からの編集と取り消し

スキルには記録に加えて、登録済みの稼働の修正・付け替え・削除と、クライアント・プロジェクト・タグの作成・変更の手順が入る（GPUI 版だけの節。共有の `integrations/` は変えない）。

```bash
track-cli search --project-id <ID> --from <ISO> --to <ISO>      # 対象を集める
track-cli update --id <ID> --id <ID> --project-id <ID> --source codex
track-cli history                                               # AI の操作一覧
track-cli undo --id <操作ID>                                    # 取り消し
```

- 確認が要る操作（`--confirmed` が無いと `confirmation_required`）: 稼働 10 件以上の変更、稼働の削除、クライアント・プロジェクトの作成、タグの削除
- 書き込みは 1 コマンドごとに `AiOperation` テーブル（`database/migrations/0016_ai_operation.sql`）へ変更前後の行と一緒に残る。直近 100 件・30 日を保持
- 取り消しは、その操作のあとで行が変わっていれば `undo_conflict` で止まる（部分的には戻さない）
- アプリは AI の操作を検知すると通知パネルを開き、「AI が N 件変更しました：…」を 1 操作 1 行で出す。行の「元に戻す」でその操作を取り消す

## 設定

`⌘,`、メニュー「Track → 設定…」、ヘッダー右の「…」メニューで別ウインドウの設定を開く。項目は Tauri 版と同じ
（外観／カレンダー／レポート（出力フォーマット・週報テンプレート）／プロジェクト／タグ／AI／バックアップと復元。メモは無し）。
プロジェクトは、左にクライアントでまとめた一覧、右に選んだプロジェクトの編集フォーム（名前・クライアント（選択式）・色・タグ・アーカイブ・削除。削除は確認してから行う。稼働があるプロジェクトは削除ボタンが押せない）を出し、変更はすぐ保存する（名前は Enter か入力欄を離れたとき）。クライアントは一覧の見出しをダブルクリックして名前を変え（Enter で保存、Esc や他の場所のクリックで取り消し）、＋の左のアイコンでアーカイブ（配下のプロジェクトも）、ゴミ箱アイコンで削除する（確認あり。稼働のないプロジェクトも一緒に消え、稼働のあるプロジェクトがあればアイコンが押せない）。
タグは 1 行 1 タグの一覧で、名前はダブルクリックで変更（Enter で保存、Esc や他の場所のクリックで取り消し）、色は丸を押して開くポップオーバーで選び、ゴミ箱（ホバーで表示）から出る確認で削除する。削除の確認はプロジェクト・クライアントも押したボタンから出るポップオーバーで、行の下には何も開かない。各行に使っているプロジェクト数とエントリー数を出す。
勤務設定・出力フォーマットは DB の `Settings`、AI・バックアップ・外観は GPUI 版専用の `gpui-config.json`（データフォルダ）に保存する。
`gpui-config.json` が無いときは、初回だけ Tauri 版の `config.json` から AI とバックアップの値を写す（以後 `config.json` は読み書きしない）。
開発中は写すバックアップ先が `~/.track-gpui` の外なら既定の `exports` にする。`prepare-db.sh --force` は `gpui-config.json` も消して移行をやり直す。

自動バックアップはアプリが起動時と 1 時間ごとに確認し、`backupIntervalHours` 経っていれば `VACUUM INTO` で
`track-auto-*.db` を保存先へ書く。開発版では保存先・復元元を `~/.track-gpui` の中に限り、iCloud Drive の候補も出さない
（本物のバックアップがそこにあるため）。

AI 生成（週報・カスタム出力）は `config.json` の `aiProvider` に従い、Codex CLI・カスタムコマンド・
Apple Intelligence ヘルパーをアプリから直接起動する。
ヘルパーのソースは `helpers/apple-intelligence/`、ビルドは `scripts/build-ai-helper.sh`（アプリと同じ `target/debug/` に置く。`release` を付けると `target/release/`。macOS 26 SDK が要る）。
アプリはまず自分の隣、次に `.app` の `Contents/Resources/`、最後にインストール済みの `/Applications/Track.app` の中を探す。

## 会話からの候補

AI との会話ログから見つけた未登録の時間を、カレンダーに候補（破線の枠）として出す。設計は `docs/superpowers/specs/2026-12-02-conversation-candidates-design.md`。

- `track-core/src/candidates/scan.rs` — `LogScanner`。ログを読む（ファイル I/O はここだけ）。大きさと更新時刻が変わっていないファイルは読み直さない。アプリは裏のスレッドで呼ぶ
- `track-core/src/candidates/allocate.rs` — 重なった時間の配分。DB も時計も使わない
- `track-core/src/candidates/sync.rs` — `sync_day`。閉じた集まり（重なりでつながった区間がすべて30分あいたもの）の配分を保存し、その日の候補を返す。保存した配分は計算し直さない
- `track-core/src/repo/candidates.rs` — 表 `CandidateWindow`・`CandidateSlice`・`FolderProject`（マイグレーション `0018`）と、登録・捨てる。同じ作業フォルダの隣り合う枠を1つの候補にまとめる（`merge_neighbours`。保存は会話ごとのまま）。フォルダのプロジェクトは、選んで登録したときと、起動のたびに一度の過去の登録からの学習（`learn_folder_projects`）で覚える
- `track-app/src/candidates.rs` — 5分ごと、ウインドウが前に出たとき、出ている期間が変わったときに読み直し、`AppState::candidates` を入れ替える
- `track-core/src/candidates/excerpt.rs` — 名前付けに渡す抜粋。候補の区間の実際の時間から、発言を均等に最大10通（1通450文字まで）選ぶ
- `track-core/src/candidates/naming.rs` — `name_candidate`。AI にタイトル・メモ（Codex・カスタムコマンドはプロジェクトの推測も）を書かせ、後始末（`tidy_title`・`tidy_memo`）と秘密の値の検査（`looks_secret`。当たれば `flagged`）をする。Apple Intelligence はタイトルとメモを別々に頼み、推測はしない。利用者の書き方の文は DB の `Settings`（`candidateTitleGuide`・`candidateMemoGuide`）、変えられない決まりはコードにある
- 表 `CandidateName`（マイグレーション `0019`）— 表示上の候補ごとの名前。鍵は、その候補をなす `CandidateSlice` の id を並べたもの（`name_key`）。失敗の回数もここに持つ
- `track-app/src/naming.rs` — 裏で1件ずつ名前を付ける（AI を呼ぶのは一度に1つ）。自動は今日とその前の3日の閉じた候補だけ。入・切と使う AI は `gpui-config.json`（`candidateNaming`・`candidateNamingProvider`。空は上の AI の設定と同じ）
- `track-app/src/calendar/register_all.rs` — 「まとめて登録」。対象は `bulk_ready`（保存済み・名前あり・印なし・`bulk_project` がある＝フォルダのプロジェクト、なければ一覧にある AI の推測）と、名前付けが入で AI が使えるときは、保存済み・名前なし・失敗が上限前の候補（プロジェクトは問わない。名前を付けたあと `bulk_project` がなければ登録しない）。推測のプロジェクトで登録するときは `register_candidate_as(.., teach: false)` で、フォルダの対応を覚えない。後者は `AppState::claim_naming` で名前付けの1つの枠を取り（裏の名前付けが走っていれば、終わったときに `naming_done` から渡される）、1件ずつ名前を付けて（`naming::name_saved`）、付いたら登録する。印が付いたもの・名前付けに失敗したものは登録しない
- 自動実行の会話（Codex の `thread_source: automation`・`source: exec`、Claude Code の `entrypoint: sdk-cli`）は候補にしない。`track-cli prepare` にも同じ決まりが効く
- テストは実際の `~/.claude`・`~/.codex` を読まず、実際の AI も呼ばない（`AppState::scan_env` が `None` のあいだは何も読まない。AI は `testing::fake_ai`）
- 開発用コピーの AI が Codex のまま起動すると、名前付けが会話の抜粋を Codex に送る。試すときは、先に `~/.track-gpui/gpui-config.json` の `candidateNamingProvider` を `apple-intelligence` にするか、`candidateNaming` を `false` にする

## 休暇と終日

カレンダーの日付の見出しのボタン（休暇・予定）から設定する。休暇は選ぶとすぐ保存する。

- 休暇: なし・休暇（1 日）・前半休・後半休（今の種類にチェックが付く）。1 日分は勤務時間から休憩 1 時間を引いた時間（10:00〜18:30 なら 7h30m）、半休はその半分。勤務日の祝日は自動で全日休暇で、メニューの「休暇にしない」で打ち消せる。見出しに「休暇」「前半休」「後半休」と出る。
- 終日（以前の直行直帰）: メニューの「終日の予定を入れる…」を押すと、その日の勤務時間に作成予定の枠が出て、新しいエントリーと同じピッカー（プロジェクト・タイトル・タグ・メモ）が開く。作成すると、勤務開始〜終了・休憩 1 時間のエントリーを作る（1 日 1 件、作り直すと置き換え）。時間の枠にプロジェクトの色の斜線のブロックで出て（ドラッグ・リサイズはできない。編集ではタイトル・プロジェクト・タグ・メモだけ変えられる）、見出しにも「終日 プロジェクト」と出る。合計やレポートにはそのプロジェクトの時間として入る。
- 休暇と終日は同じ日に両方持てない（後から選んだ方が残る）。
- レポートのツールバーの「休暇を含める」で、明細に「休暇」の行を足し、合計・割合・草グラフにも入れる。絞り込み中と「週の合計をコピー」「月の合計をコピー」には入れない。「休暇」の行を開くと日ごとの内訳（休暇・前半休・後半休・祝日）が出て、「同じタイトルでまとめる」では種類ごとにまとまる。
- レポートの明細の時間（行・合計）は、押すとコピーできる。表示が 1h 30m でも、コピーするのは 1.5 のような単位なしの 10 進数（「合計をコピー」と同じ形）。「割合」は、開いた中の行も期間全体に対する割合。
- 開いた中の予定の行を押すと、カレンダーに移ってその予定を選び、見えるところまで動かす（稼働日でない日の予定なら「1週間」の表示にする）。「まとめる」で束ねた行と休暇の行からは移らない。
- 休暇の日はカレンダーの勤務時間の明るい背景を出さない（半休は休憩なしで働く半日分＝ 1 日分の半分だけを残す。10:00〜18:30 なら後半休は 10:00〜13:45、前半休は 14:45〜18:30）。

## 見た目

色は `crates/track-app/src/ui/theme.rs` の `Palette` を意味の名前で引く（`palette(cx)`）。生の色は書かない（テストで確かめている）。
明るい配色（`Palette::light`）と暗い配色（`Palette::dark`）があり、設定の「外観」（自動／明るい／暗い）で選ぶ。自動は macOS の外観に従い、起動中の切り替えにも追従する。数字は等幅（`MONO`）。

## 開発用

- `scripts/winshot.sh out.png` — アプリのウインドウだけをスクリーンショットする
- `scripts/seed-demo.py <空のフォルダ>` — README のスクリーンショット用に、架空のクライアント・プロジェクト・約 1 年半分の稼働と、「会話からの候補」になる会話ログを入れる（本物のデータは写さない。`docs/images/` は 1440px 幅に縮めて置く）
- `TRACK_GPUI_PAGE=reports cargo run` — レポート画面から起動する
- `TRACK_GPUI_WINDOW=1440x900` — 起動時のウインドウサイズ
- `TRACK_GPUI_APPEARANCE=light|dark` — 外観の設定と macOS の外観より優先して明暗を決める（撮影用）
- `TRACK_GPUI_SETTINGS=<appearance|calendar|reports|projects|ai|backup>` — 起動時に設定ウインドウをその項目で開く（`winshot.sh` はどちらかのウインドウを撮るので、設定だけ撮るときはウインドウ ID を指定する）
