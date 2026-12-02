<p align="center">
  <img src="packaging/icon-256.png" width="128" height="128" alt="Track のアイコン">
</p>

<h1 align="center">Track</h1>

<p align="center">
  <b>カレンダーに置くだけで、稼働がたまる。</b>
</p>

<p align="center">
  <a href="https://github.com/nemooon/track/releases/latest"><img src="https://img.shields.io/github/v/release/nemooon/track?label=%E6%9C%80%E6%96%B0%E7%89%88&color=2fbfa0" alt="最新版"></a>
  <a href="#インストール"><img src="https://img.shields.io/badge/Homebrew-nemooon%2Ftap%2Ftrack-fbb040?logo=homebrew&logoColor=white" alt="Homebrew"></a>
  <img src="https://img.shields.io/badge/macOS-13%2B-555?logo=apple&logoColor=white" alt="macOS 13 以降">
  <img src="https://img.shields.io/badge/Apple%20%E3%82%B7%E3%83%AA%E3%82%B3%E3%83%B3-M1%2B-555" alt="Apple シリコン">
  <img src="https://img.shields.io/badge/Codex%20%2F%20Claude%20Code-%E5%AF%BE%E5%BF%9C-6b5bd6" alt="Codex / Claude Code 対応">
</p>

Mac のための稼働記録アプリです。空いた時間に予定のようにブロックを置いていくと、そのまま稼働の記録になります。
記録は自分の Mac の中にだけ保存されます。Codex や Claude Code に「今日の作業を記録して」と頼むこともできます。

![カレンダー：1 週間の稼働をブロックで並べ、下に日ごとの合計を出す](docs/images/calendar.png)

## できること

- **カレンダーで記録**：空いた時間をドラッグすると、プロジェクト・タイトル・タグを選ぶ画面が開きます。ブロックはドラッグで動かし、端を引いて長さを変えられます
- **まとめて操作**：Shift クリックや ⌘A で複数を選んで一括削除。右クリックで編集・複製・削除。⌘Z で取り消し、⌘⇧Z でやり直し
- **レポート**：週・月の合計をクライアント・プロジェクト・タグ別に集計。週報のコピーや、AI での週報づくりもできます
- **会話からの候補**：Claude Code と Codex の会話ログを読み、まだ登録していない稼働をカレンダーに候補として出します。押して開き、内容を確かめて登録します
- **AI から記録**：Codex と Claude Code 用のスキルを入れると、会話の中から稼働を提案・登録・修正できます。AI がした変更は通知パネルから取り消せます
- **休暇と終日の予定**：休暇（1 日・前半休・後半休）と、1 日まるごとの予定を日付のメニューから入れられます。勤務日の祝日は自動で休暇になります
- **自動バックアップ**：設定した間隔でデータベースの控えを取ります。iCloud Drive にも置けます

![レポート：プロジェクトごとの時間と割合](docs/images/reports.png)

## 必要なもの

- macOS 13 以降、Apple シリコン（M1 以降）の Mac
- [Homebrew](https://brew.sh/ja/)
- AI での週報づくりに Apple Intelligence を使う場合は macOS 26 以降（Codex や任意のコマンドも選べます）

## インストール

```bash
brew install --cask nemooon/tap/track
```

Track は Apple の開発者署名をしていないため、初回は macOS に止められることがあります。そのときは次のコマンドを実行してから開いてください。

```bash
xattr -dr com.apple.quarantine /Applications/Track.app
```

### Windows（アルファ版）

Windows 10／11（64 ビット）で動きます。[Releases](https://github.com/nemooon/track/releases) から次のどちらかをダウンロードしてください。

- **インストーラー**（`Track-<版>-setup.exe`）：管理者の権限なしで `%LOCALAPPDATA%\Programs\Track` に入ります。スタートメニューに Track ができ、`track-cli` を PATH に足せます
- **zip**（`Track-<版>-windows-x64.zip`）：好きな場所に展開して `Track.exe` を開きます

Track は署名をしていないため、初回は Windows の SmartScreen（知らないアプリを止める画面）が「Windows によって PC が保護されました」と出します。「詳細情報」を押し、「実行」を押すと起動できます。

Windows 版の違い：

- ショートカットは ⌘ の代わりに Ctrl です（全画面は F11、終了は Alt+F4）
- 記録は `%APPDATA%\Track` に保存します
- ウインドウを閉じると終了します
- AI での生成は Codex かカスタムコマンドを選びます（Apple Intelligence はありません）
- アップデートは「…」メニュー →「アップデートを確認…」から。インストーラーで入れた Track は、その場で新しい版をダウンロードし、「再起動」を押すと入れ替えて開き直します。zip で入れた Track は、リリースのページから新しい zip をダウンロードして入れ替えます。どちらも記録と設定はそのまま引き継ぎます
- アンインストールは Windows の「設定 → アプリ → インストールされているアプリ」から。記録（`%APPDATA%\Track`）は残ります

## はじめに

1. **設定を開く**（⌘, または右上の「…」メニュー →「設定…」）
2. **カレンダー**で勤務時間と勤務日を決める（初期値は 10:00〜18:30、月〜金）
3. **プロジェクト**でクライアントとプロジェクトを作る（色やタグも付けられます）
4. カレンダーに戻り、空いた時間をドラッグして記録する

## よく使う操作

| 操作 | キー・マウス |
| --- | --- |
| カレンダー／レポートを切り替え | ⌘1 ／ ⌘2 |
| 前の期間・次の期間・今日 | ⌘[ ／ ⌘] ／ ⌘T |
| 時間軸の拡大・縮小 | ⌘+ ／ ⌘- |
| 隣のエントリーを選ぶ | 方向キー（Shift を押すと選択に足す） |
| 表示中のエントリーを全部選ぶ | ⌘A |
| 選んだエントリーを消す | Delete |
| 取り消す・やり直す | ⌘Z ／ ⌘⇧Z |
| 編集・複製・削除 | エントリーを右クリック（ダブルクリックでも編集） |
| 休暇・終日の予定 | 日付の右のアイコン |
| 設定 | ⌘, |

## AI と使う

右上の「…」メニュー →「スキルのインストール…」で、Codex と Claude Code にスキルを入れます。

- **Codex**：`$track` で呼び出します
- **Claude Code**：`/track` で呼び出します

### 会話からの候補

Track を開いているあいだ、Claude Code と Codex の会話ログ（`~/.claude/projects` と `~/.codex/sessions`）を5分ごとに読み、まだ登録していない時間を、カレンダーに破線の枠で出します。読むのはこの端末の中のログだけで、外には何も送りません。

- 枠を押すと、時間・プロジェクト・タイトル・メモを直して「登録」できます。要らない候補は「捨てる」で消せます（捨てた候補はもう出ません）
- タイトルには会話の題が入っています。対外的に見せる内容に直してから登録してください
- プロジェクトは、同じ作業フォルダで前に登録したときのもの（スキルで登録した分も含む）が入り、枠にも出ます
- 同じ作業フォルダの会話が続いているときは、会話が何本あっても1つの枠にまとめて出します
- 複数の会話を同時に進めた時間は、自分が発言していた会話に等分します。合計が実際の時間を超えることはありません
- まだ続いている会話は「作業中」と出ます。押せば、今の時点までを登録できます。続きは、また候補として出ます
- 予約からの自動実行など、自分が操作していない会話は候補に出しません
- 設定の「AI」→「会話からの候補」で、出す・出さないを切り替えられます

### スキル

その日の会話から未記録の作業を提案して登録するほか、登録済みの稼働の修正・付け替え・削除、クライアント・プロジェクト・タグの作成もできます。多くの件数を変える操作や削除は、実行前に確認を求めます。AI がした変更は Track の通知パネルに出て、そこから元に戻せます。

## データとバックアップ

- 記録は `~/.track/track.db`（SQLite）に保存されます。外部のサーバーには送りません
- 自動バックアップは、設定の「バックアップと復元」で保存先・間隔・残す数を決められます（初期値は 24 時間ごと、30 個まで）。同じ画面から復元もできます

## アップデート

右上の「…」メニュー →「アップデートを確認…」で、新しい版があればその場で更新できます（隔離属性も Track が外します）。

ターミナルから更新するときは、インストールのときと同じく隔離属性が付き直すので、続けて外してください。

```bash
brew upgrade --cask nemooon/tap/track
```

```bash
xattr -dr com.apple.quarantine /Applications/Track.app
```

### 0.7 以前（Tauri 版）から上げた方へ

- 記録（`~/.track`）はそのまま引き継ぎます
- メモと外部カレンダー連携はなくなりました（データは消えていません）
- AI のスキルは「スキルのインストール…」で入れ直してください

## アンインストール

```bash
brew uninstall --cask track
```

記録（`~/.track`）は残ります。不要なら手で消してください。

## 開発

作り方・構成・リリースの手順は [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) にあります。不具合や要望は [Issues](https://github.com/nemooon/track/issues) へ（アプリのメニュー「ヘルプ → 問題を報告…」からも開けます）。
