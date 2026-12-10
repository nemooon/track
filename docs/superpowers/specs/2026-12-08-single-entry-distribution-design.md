# 配り方を 1 つにする（DMG で入れて、アプリの中で更新。Homebrew はやめる）

関連: #11（zip・DMG で入れた Track も、自動でダウンロードして入れ替える）

## 目的

Mac 版の入口を 1 つにする。今は Homebrew（cask）と zip・DMG の 2 通りがあり、アプリの中から更新できるのは Homebrew で入れたときだけ。入れ方によって手順も案内も変わるのをやめる。

- 入れる：サイトか README から DMG をダウンロードして、アプリケーションフォルダへドラッグする
- 更新する：入れ方に関係なく、「アップデートを確認…」の窓から Track が自分で入れ替える

## やること・やらないこと

やること

- Mac 版の Track が、Release の zip を自分で取ってきて入れ替える（#11）
- Homebrew を使う更新のコードを消す
- README・サイト・開発向けの説明を、DMG で入れる手順に書き換える
- 今 Homebrew で使っている人が、何もしなくても新しい流れに移れるようにする
- cask を更新するワークフローをやめる

やらないこと

- Apple の開発者署名と公証。今までどおりその場の署名（アドホック）のまま。初回に `xattr` か「このまま開く」が要るのは変わらない
- Windows 版。更新の流れ（インストーラー）はそのまま
- Sparkle などの既製の更新の仕組み
- ボタンを押さずに裏で勝手に更新すること

こうなったら失敗

- 更新の途中で止まって、開ける Track.app がどこにもなくなる
- 更新が記録（`~/.track`）やバックアップに触れる
- 確かめていないファイルを入れてしまう

## 前提（コードと Release で確かめたこと）

- 新しい版の確認は `track-core/src/update.rs` の `fetch_latest` が、GitHub の最新リリースを `/usr/bin/curl` で読む
- 最新リリースの答えには、ファイルごとに `digest`（`sha256:…`）が入っている。v0.8.2 の `Track-0.8.2.zip` と `Track_0.8.2.dmg` の両方で確かめた。なので、ハッシュを別のファイルで載せる必要はない（#11 の「1. 配る側」は不要になる）
- `sha2` は `track-core` がすでに使っている
- Track はキーチェーンを使っていない（`keychain`・`SecItem`・`security-framework` はコードにない）。版ごとに署名の印が変わっても、許可を聞き直されるものはない
- `curl` で取ったファイルと、そこから `ditto` で展開したものには隔離属性が付かない。アプリの中からの更新では `xattr` は要らない
- 更新の窓の「再起動」は `cx.restart()`（`track-app/src/ui/update.rs` の `finish`）。同じ場所の Track.app を開き直す
- `scripts/release.sh` は `Track-<版>.zip` と `Track_<版>.dmg` を Release に載せる。公開をきっかけに `bump-cask.yml` が tap の cask を書き換える

## 進め方の案

入口をどれにするか、3 つを比べた。

- 案 A：インストール用の 1 行コマンド（`curl … | sh`）。スクリプトが zip を取ってきて置く。隔離属性が付かないので `xattr` が要らず、手順はいちばん短い。ただしターミナルが前提になり、中身を見ずにスクリプトを走らせる形になる
- 案 B（採用）：DMG をダウンロードして、アプリケーションフォルダへドラッグする。Mac のアプリとしていちばん普通の入れ方。署名をしていないので、初回の `xattr` か「このまま開く」は残る
- 案 C：zip をダウンロードして、自分で展開して移す。載せるファイルは 1 つで済むが、置き場所の案内が弱く、ダウンロードフォルダのまま開かれやすい

Homebrew を残したまま DMG も案内する形は、入口が 2 つのままなので外した。

根本さんが B を選んだ。

## 作るもの

### 1. Mac 版の更新（`track-core/src/update.rs`、`track-app/src/ui/update.rs`）

流れは Windows 版と同じ 2 段にする。「アップデート」で取ってきて確かめるところまで、「再起動」で入れ替えて開き直す。取ってきている間、Track はそのまま使える。

「アップデート」を押したとき

1. 最新リリースの答えから、`Track-<版>.zip` の `digest` を読む。なければ何もせずエラーにする
2. zip を `curl` で一時フォルダに取る（`.part` の名前で取り、確かめてから名前を変える。Windows 版と同じ）。取ってくる先は `TRACK_UPDATE_DOWNLOAD_BASE` で差し替えられるようにする（Windows 版と同じ決まり）
3. 取った zip の SHA-256 を `digest` と照らし合わせる。合わなければ消してエラーにする
4. `ditto -x -k` で展開する。展開先は、今の Track.app と同じフォルダの中に作る隠しフォルダ（同じボリュームなので、あとの入れ替えが名前の付け替えだけで済む）
5. 展開した Track.app を確かめる。どれか 1 つでも合わなければ消してエラーにする
   - `codesign --verify --deep --strict` が通る
   - `Info.plist` の `CFBundleShortVersionString` がリリースの版と同じ
   - `CFBundleIdentifier` が `com.nemooon.track`

「再起動」を押したとき

1. 今の Track.app を同じフォルダの中で別の名前に退避する
2. 展開しておいた Track.app を、元の名前の場所に置く。失敗したら退避したものを戻してエラーにする
3. `cx.restart()` で開き直す
4. 退避した古い Track.app と展開用のフォルダは、新しい Track が起動したときに消す。更新が途中で終わって残ったものも、同じく起動のときに片付ける

自分で入れ替えられないとき

次のどれかに当たるときは「アップデート」を出さず、今と同じ手作業の案内（ダウンロードページを開くボタンと、`xattr` のコマンド）を出す。案内の一文は理由に合わせる。

- Track.app のあるフォルダに書き込めない（管理者でないユーザーの `/Applications` など）
- DMG の中から直接開いている、または macOS が別の場所に移して動かしている（パスが `/Volumes/` で始まる、または `/AppTranslocation/` を含む）。このときは「アプリケーションフォルダに移してから開き直してください」と伝える
- `.app` の中から動いていない（開発版）

消すもの

- Homebrew を使う更新：`HOMEBREW_TRACK_CASK`、`homebrew_executable`、`CASKROOMS`、`installed_by_homebrew`、`parse_brew_cask_version`、`installed_track_version`、`run_homebrew_update`、`remove_quarantine`、`XATTR` と、そのテスト
- 窓の文言の「Homebrew から」「Homebrew で入れていないため」

`QUARANTINE_COMMAND` は、手作業の案内でまだ使うので残す。

開発版の見本（`TRACK_GPUI_UPDATE_PREVIEW`・`TRACK_GPUI_UPDATE_DOWNLOAD`）は今の意味のまま。前者だけなら何もせず成功、後者も付けると手作業の案内を出す。

### 2. 配る側（`scripts/release.sh`）

- DMG を、版の入らない決まった名前 `Track.dmg` でも Release に載せる。サイトと README のボタンを `https://github.com/nemooon/track/releases/latest/download/Track.dmg` に向けて、押せばそのまま落ちるようにするため
- zip は今の名前（`Track-<版>.zip`）のまま。アプリの更新が使う

### 3. 利用者向けの文面（`README.md`、`site/index.html`）

- インストール：DMG をダウンロード → 開いて Track をアプリケーションフォルダへドラッグ → 初回に止められたら `xattr`（今の説明のまま）
- 必要なものから Homebrew を外す。README のバッジも外す
- アップデート：「アップデートを確認…」だけにする。`brew upgrade` の手順は消す
- アンインストール：Track.app をゴミ箱へ。記録（`~/.track`）は残る、の一文はそのまま
- 「Homebrew で入れた方へ」を README に短く残す：そのまま使い続けられ、更新はアプリの中からになること。`brew uninstall --cask track` を実行すると Track.app ごと消えること
- サイトの先頭と「インストール」の節は、コマンドの箱を「ダウンロード」のボタンに替える。見出しの「Homebrew で 1 行」も替える

### 4. 開発向けの説明（`docs/DEVELOPMENT.md`、`CLAUDE.md`）

- リリースの説明から cask の話を外し、Mac の更新の仕組みを Windows と同じ形で書く
- 手元で通しで試す手順を Mac 用にも書く（`TRACK_UPDATE_LATEST_URL` と `TRACK_UPDATE_DOWNLOAD_BASE` を使う。`latest.json` には `assets` の `name` と `digest` も要る）
- `CLAUDE.md` の `TRACK_GPUI_UPDATE_DOWNLOAD` と `release.sh` の説明を合わせる

## 今 Homebrew で使っている人の移し方

0.8.2 までの Track は、Homebrew で入れていると `brew upgrade` でしか更新できない。なので 2 回に分ける。

1 回目（次の版。#11 を閉じる）

- 上の「作るもの」1〜4 を全部入れる
- `bump-cask.yml` はまだ残す。この版を公開すると cask がこの版になり、Homebrew の人は今までどおり「アップデート」（中身は `brew upgrade`）でこの版に上がる
- この版からは、入れ方に関係なく Track が自分で更新する

2 回目（1 回目の版を公開して、cask が書き換わったのを確かめたあと）

- `.github/workflows/bump-cask.yml` を消す
- `scripts/release.sh`・`docs/DEVELOPMENT.md`・`CLAUDE.md` に残った cask の記述と、`packaging/homebrew/track.rb.template` を消す
- このリポジトリの外でやること（手作業）：シークレット `TAP_GITHUB_TOKEN` を消す。`nemooon/homebrew-tap` の `Casks/track.rb` に廃止の印を付ける

0.8.2 までを zip・DMG で入れた人は、今の案内どおりに一度だけ手で入れ替える。その次からは自分で更新される。

2 回目をいつやるか：1 回目の版を公開して cask が書き換わったら、すぐやる（根本さんが決めた）

分かったうえで受け入れること：0.8.2 までの Track は、`brew upgrade` のあとに「cask の版が最新リリースと同じか」を確かめる（`run_homebrew_update`）。cask を止めたあとにさらに新しい版が出ると、0.8.2 のままの Homebrew の人が「アップデート」を押したとき、中身は 1 回目の版に入れ替わるのに、窓には「Homebrew にはまだ反映されていません。少し待ってから…」と出る。Track を開き直せば 1 回目の版になって、そこからは自分で更新される。README の「Homebrew で入れた方へ」に、この場合は Track を開き直すよう一文を足す。

## 最初に試すこと（macOS の「アプリの管理」）

macOS 13 以降には、あるアプリが別のアプリの中身を書き換えたり消したりするのを止める仕組み（プライバシーとセキュリティの「アプリの管理」）がある。Track はその場の署名でチーム ID がなく、版ごとに署名が違うので、次の 2 つが止められたり、許可を聞かれたりするかもしれない。コードを読むだけでは分からない。

- 動いている Track が、自分の Track.app を退避して新しいものを置く
- 新しい Track が、退避した古い Track.app を消す

実装の最初に、パッケージ版を `/Applications` に置いて実際に試す。結果で次のように決める。

- 何も聞かれずに通る：この設計のまま
- macOS が一度だけ許可を聞く：そのまま進める（macOS 自身の確認なので受け入れる）。断られたら手作業の案内に戻す
- 入れ替えが通らない：設計に戻って根本さんと相談する
- 古いものを消すところだけ通らない：退避先を一時フォルダ（同じボリュームなら）にするなど、消さずに済む形に変える。隠れた古い Track.app を `/Applications` に残したままにはしない

試した結果（2026-12-08、macOS 27.2.1、`/Applications/TrackSpike/` に置いたその場の署名のパッケージ版 0.8.2 と 0.8.3、`open -n` で起動）：

- 入れ替え：通った。0.8.2 が自分の Track.app を `.Track-update/Track-old.app` へ `rename` し、0.8.3 を元の場所へ `rename` して、どちらもエラーなし
- 消去：通った。入れ替わった 0.8.3 が `.Track-update` を `remove_dir_all` して、エラーなし。よってこの設計のまま進める
- 画面に確認や通知が出たかは見ていない（ログで判断した）。2 つの .app はダウンロードではなくターミナルからコピーしたもの

通しで試した結果（2026-12-10、同じ環境、できあがったパッケージ版 0.8.2 → 0.8.3）：根本さんが「アップデート」→「再起動」まで操作し、macOS の確認や通知は出なかった。0.8.3 が自動で開き直り、`.Track-update` は残らなかった

## 気をつけること

- サイトは `main` に入るとすぐ公開される。`Track.dmg` は 1 回目の版を公開するまで Release にないので、その間ボタンは 404 になる。1 回目を `main` に入れたら、続けてリリースする
- Homebrew で入れた Track が自分で更新したあとも、Homebrew の記録は古い版のまま残る。害はないが、`brew uninstall --cask track` は Track.app を消す。README に書く
- 入れ替えのあいだも、今動いている Track は退避した先からそのまま動く。入れ替えから再起動までを間を空けずに行う

## 確かめ方

- `update.rs` の各段階を、一時フォルダの偽の Track.app で単体テストする：`digest` の読み取り、ハッシュの照合（合う・合わない）、版と ID の確かめ、退避と巻き戻し、起動時の片付け、自分で入れ替えられない場合の判定（書き込めない・`/Volumes/`・`/AppTranslocation/`）
- 窓のテスト（`app_tests.rs`）を、Homebrew の代わりに新しい流れの見本で通す
- パッケージ版で通しで試す：一つ前の版を入れ、`TRACK_DATA_DIR="$HOME/.track-gpui"` と、手元の `latest.json`・zip を指す `TRACK_UPDATE_LATEST_URL`・`TRACK_UPDATE_DOWNLOAD_BASE` を付けて起動し、入れ替わって開き直すこと、古いものが残らないことを見る
- `cargo test --workspace` と `cargo clippy --workspace --all-targets`（`--features track-core/real-data` を付けた形でも）

## 私の判断（根本さんが決めたことではないもの）

- 署名と公証は今回入れない
- ハッシュは Release の `digest` を使い、別のファイルは載せない
- 入れ替えるのは「再起動」を押したとき。取ってきて確かめるところまでを先に済ませる
- DMG を `Track.dmg` の名前でも載せて、ボタンから直接落とせるようにする
- Homebrew の更新のコードは 1 回目で全部消す。cask は 1 回目の版まで届けて、そこで止める
- 自分で入れ替えられないときは、パスワードを聞いて続けるのではなく、手作業の案内に戻す
- macOS の「アプリの管理」が一度だけ許可を聞くのは受け入れる

## 作る人に任せること

- 退避先と展開用フォルダの名前、起動時の片付けをどこで呼ぶか
- 関数の分け方と、テスト用の差し替え口の形（`UpdateSource` に合わせる）
- 窓と README・サイトの細かい言い回し、サイトのボタンの見た目
- tap の cask に付ける廃止の印の書き方
