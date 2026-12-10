# 配り方を 1 つにする Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Mac 版の Track を、DMG で入れてアプリの中で更新する形にそろえ、Homebrew を使う更新と cask の更新をやめる（#11）。

**Architecture:** 取ってきて確かめる・入れ替える・片付けるは、パスを引数に取る関数として `track-core/src/self_update.rs` に置き、一時フォルダの偽の Track.app でテストする。`track-core/src/update.rs` は Release の読み取りとダウンロードを受け持ち、Homebrew の部分を消す。窓（`track-app/src/ui/update.rs`）は Windows と同じ 2 段（「アップデート」で用意、「再起動」で入れ替え）で、`UpdateSource` の中身を差し替えるだけにする。

**Tech Stack:** Rust、GPUI、`sha2`（導入済み）、macOS の `/usr/bin/curl`・`/usr/bin/ditto`・`/usr/bin/codesign`・`/usr/bin/plutil`

**Spec:** docs/superpowers/specs/2026-12-08-single-entry-distribution-design.md

## Global Constraints

- 署名はその場の署名（アドホック）のまま。公証はしない。
- ハッシュは最新リリースの答えの `assets[].digest`（`sha256:<hex>`）を使う。別のファイルは載せない。
- zip の名前は `Track-<版>.zip`、中身の先頭は `Track.app`。ID は `com.nemooon.track`。
- 入れ替えるのは「再起動」を押したときだけ。「アップデート」は取ってきて確かめるところまで。
- 自分で入れ替えられないときはパスワードを聞かず、手作業の案内に戻す。
- 更新は `~/.track` とバックアップに触れない。触るのは Track.app のあるフォルダと一時フォルダだけ。
- 開発版（`track_core::guard::GUARDED`）は何も入れ替えない。`TRACK_GPUI_UPDATE_PREVIEW`・`TRACK_GPUI_UPDATE_DOWNLOAD` の意味は変えない。
- Windows の流れ（インストーラー）は動きを変えない。`self_update.rs` は Windows でもビルドが通ること（`ditto` などを使うテストは `#[cfg(target_os = "macos")]`）。
- 色は `palette(cx)` から。clippy 警告ゼロ（`--features track-core/real-data` 付きでも）。
- リリースの公開（`scripts/release.sh`）と tap・シークレットの変更は、この計画の作業ではやらない。根本さんが行う。
- Task 1〜8 が 1 回目（1 本の PR、#11 を閉じる）。Task 9 は 2 回目で、1 回目の版を公開して cask が書き換わったあとに別の PR でやる。

## Review Focus

- `digest` のない Release（古い形の `latest.json`、GitHub が付けなかった場合）：何も取らず、何も置かずにエラーを出す。→ Task 3
- 前回の途中で残った `.Track-update` がある、または「アップデート」のあと「あとで」で閉じてもう一度「アップデート」：作り直して同じ結果になる。→ Task 3
- Track.app の名前や場所が変えられている（`~/Applications/Track 2.app` など）：その名前のまま、その場所で入れ替わる（`Track.app` を決め打ちしない）。→ Task 4
- 入れ替えの 2 手目（新しいものを置く）が失敗：元の Track.app が元の場所に戻り、開ける。→ Task 4
- 取ってきたものが zip でない（エラーページなど）、または中の版が違う：ハッシュか版の確かめで止まり、展開したものを残さない。→ Task 3

---

### Task 1: macOS の「アプリの管理」を試す（根本さんと一緒に）

画面に出る確認を見る必要があるので、根本さんが画面を見られるときにやる。試すためのコードはコミットしない。

**Files:** 一時的に `crates/track-app/src/main.rs`（終わったら戻す）。結果は spec の「最初に試すこと」に追記する。

- [ ] `main.rs` の起動直後に、試し用の分岐を足す（コミットしない）：`TRACK_SPIKE_NEW_APP=<新しい .app>` があれば、自分の .app（`track_core::update::current_app_bundle()`）を同じフォルダの `.Track-update/Track-old.app` へ `rename`、新しい .app を元の場所へ `rename` し、結果（成功か、エラーの文面）を `$TMPDIR/track-spike.log` に書く。`TRACK_SPIKE_REMOVE_OLD=1` があれば `.Track-update` を `remove_dir_all` して同じく結果を書く。
- [ ] `Cargo.toml` の版を一時的に 2 通りにして `scripts/package.sh` を 2 回回し、古い方を `/Applications/TrackSpike/Track.app`、新しい方を `/Applications/TrackSpike/new/Track.app` に置く（根本さんの入れている `/Applications/Track.app` には触れない）。版は元に戻す（`Cargo.lock` も）。
- [ ] `open --env TRACK_DATA_DIR="$HOME/.track-gpui" --env TRACK_SPIKE_NEW_APP=/Applications/TrackSpike/new/Track.app /Applications/TrackSpike/Track.app` で開き、ログと、macOS が確認を出したかを見る。
- [ ] 続けて `open --env TRACK_DATA_DIR="$HOME/.track-gpui" --env TRACK_SPIKE_REMOVE_OLD=1 /Applications/TrackSpike/Track.app`（入れ替わった新しい方）で、古いものを消せるかを見る。
- [ ] 結果を spec の「最初に試すこと」の下に 3 行で書く（入れ替え・消去それぞれ：通った／確認が出た／断られた、試した macOS の版）。`/Applications/TrackSpike` を消し、`main.rs` を戻す（`git diff` が spec だけになること）。
- [ ] spec の決まりで進み方を決める：どちらも通る・確認が一度出るだけ → Task 2 へ。入れ替えが通らない → 止めて根本さんと相談。消去だけ通らない → Task 4 の退避先を `std::env::temp_dir()`（同じボリュームのときだけ。違えば手作業の案内）に変えてから進む。
- [ ] コミット：`docs(spec): 「アプリの管理」を試した結果を足す`

### Task 2: Release から zip のハッシュを読み、zip を取ってくる

**Files:** Modify `crates/track-core/src/update.rs`、`crates/track-core/src/update_tests.rs`。`Release` を作っている `crates/track-app/src/ui/update.rs`・`crates/track-app/src/app_tests.rs` はビルドが通るように足すだけ。

**Interfaces（後のタスクが使う）:**
- `pub struct Asset { pub name: String, pub digest: Option<String> }` — `digest` は `sha256:` を外した 16 進（小文字）。
- `Release` に `pub assets: Vec<Asset>` を足し、`#[derive(Default)]` を付ける。
- `pub fn zip_name(version: &str) -> String` — `Track-{version}.zip`
- `pub fn zip_digest(release: &Release) -> Option<&str>` — `zip_name(&release.version)` と同じ名前の `Asset` の `digest`。
- `pub fn zip_url(version: &str) -> String` — `installer_url` と同じ決まり（`TRACK_UPDATE_DOWNLOAD_BASE` があればそのフォルダ、なければ `https://github.com/nemooon/track/releases/download/v{version}/`）。
- `pub fn download_zip(version: &str) -> Result<PathBuf, String>` — `std::env::temp_dir()/Track-{version}.zip` へ。`.part` で取ってから名前を変える（`download_installer` と同じ形。`curl -fsSL --max-time 600`）。中身の確かめは Task 3。

- [ ] テスト `reads_the_assets_and_their_digests`：`{"tag_name":"v0.9.0","assets":[{"name":"Track-0.9.0.zip","digest":"sha256:ABCD"},{"name":"Track.dmg"}]}` → `assets.len() == 2`、`zip_digest == Some("abcd")`。`assets` のない JSON → `assets` は空で `zip_digest == None`。`digest` が `sha256:` で始まらない → `None`。
- [ ] テスト `the_zip_comes_from_the_release`：`zip_url("0.9.0")` が `https://github.com/nemooon/track/releases/download/v0.9.0/Track-0.9.0.zip`（既存の `the_windows_installer_comes_from_the_release` と同じ書き方で、環境変数を触るなら同じ守り方をする）。
- [ ] `cargo test -p track-core update` が落ちるのを見る → 実装 → 通るのを見る。`cargo build --workspace` が通ること。
- [ ] コミット：`feat(update): リリースの zip とそのハッシュを読む`

### Task 3: 自分で入れ替えられるかの判定と、取ってきたものの確かめ

**Files:** Create `crates/track-core/src/self_update.rs`、`crates/track-core/src/self_update_tests.rs`。Modify `crates/track-core/src/lib.rs`（`pub mod self_update;` と `#[cfg(test)] mod self_update_tests;`）。

**Interfaces:**
- Consumes: `update::{Release, zip_digest, download_zip}`
- `pub enum Blocked { NotAnApp, RunFromElsewhere, NotWritable }`（`Clone, Copy, Debug, PartialEq, Eq`）
- `pub fn blocked(app: Option<&Path>) -> Option<Blocked>` — `None` → `NotAnApp`。パスが `/Volumes/` で始まるか `/AppTranslocation/` を含む → `RunFromElsewhere`。親フォルダに書けない → `NotWritable`（実際に小さなファイルを作って消して確かめる）。
- `pub fn staging_dir(app: &Path) -> PathBuf` — `<app の親>/.Track-update`
- `pub fn staged_app(app: &Path) -> PathBuf` — `staging_dir(app)/Track.app`
- `pub fn sha256_hex(path: &Path) -> Result<String, String>`
- `pub fn check_bundle(app: &Path, version: &str) -> Result<(), String>` — `codesign --verify --deep --strict` が通る、`plutil -extract CFBundleShortVersionString raw -o - <Info.plist>` が `version`、同じく `CFBundleIdentifier` が `com.nemooon.track`。
- `pub fn prepare(app: &Path, version: &str, digest: &str, zip: &Path) -> Result<(), String>` — `zip` のハッシュを `digest` と比べる（大文字小文字は無視）→ `staging_dir` を消して作り直す → `ditto -x -k zip staging_dir` → `check_bundle(staged_app, version)`。どこで失敗しても `staging_dir` と `zip` を消してからエラーを返す。成功したら `zip` を消す。
- `pub fn download_and_prepare(release: &Release, app: &Path) -> Result<(), String>` — `zip_digest` がなければ何も取らずに「リリースにハッシュがないため、アップデートできません。」。あれば `download_zip` → `prepare`。

エラーの文面は日本語で、何が合わなかったかを言う（例：「ダウンロードしたファイルが壊れています（ハッシュが合いません）。」「バージョンが合いません（期待: 0.9.0、実際: 0.8.2）。」）。

テストは `#[cfg(target_os = "macos")]`。偽の Track.app は、テスト用の関数 `fake_app(dir, name, version, id)` で作る：`Contents/MacOS/track-gpui` に `/usr/bin/true` をコピー、`Contents/Info.plist` に版と ID（`CFBundleExecutable` は `track-gpui`）を書き、`codesign --force --deep --sign -` する。zip は `ditto -c -k --sequesterRsrc --keepParent`（`release.sh` と同じ）で作る。

- [ ] テスト `blocked_reasons`：`None` → `NotAnApp`。`/Volumes/Track 0.9.0/Track.app` → `RunFromElsewhere`。`/private/var/folders/x/AppTranslocation/y/d/Track.app` → `RunFromElsewhere`。一時フォルダの `Track.app` → `None`。親を読み取り専用（`0o555`）にする → `NotWritable`（終わったら権限を戻す）。
- [ ] テスト `prepare_unpacks_a_good_zip`：版 `9.0.0` の偽アプリの zip と正しいハッシュ → `Ok`、`staged_app` があり、`check_bundle(staged_app, "9.0.0")` が通り、zip は消えている。今の `app`（版 `8.0.0` の偽アプリ）は触られていない。
- [ ] テスト `prepare_refuses_a_wrong_hash`：ハッシュを 1 文字変える → `Err`、`staging_dir` も zip もない。
- [ ] テスト `prepare_refuses_another_version_or_id`：zip の中の版が `8.9.0` → `Err`。ID が `com.example.other` → `Err`。どちらも `staging_dir` がない。
- [ ] テスト `prepare_refuses_a_file_that_is_not_a_zip`：中身が `<html>` のファイルと、そのファイルの正しいハッシュ → `Err`（展開で止まる）、`staging_dir` がない。
- [ ] テスト `prepare_starts_over_from_leftovers`：`staging_dir` に古いごみ（別の版の `Track.app` と余計なファイル）を置いてから `prepare` → `Ok`、ごみは消えて新しい版だけがある。続けてもう一度同じ `prepare`（zip を作り直して）→ 同じ結果。
- [ ] テスト `no_digest_means_no_download`：`assets` が空の `Release` で `download_and_prepare` → `Err`、`staging_dir` がない（ネットワークに出ない）。
- [ ] `cargo test -p track-core self_update` が落ちるのを見る → 実装 → 通るのを見る。
- [ ] コミット：`feat(update): 取ってきた Track.app を確かめて用意する`

### Task 4: 入れ替えと片付け

**Files:** Modify `crates/track-core/src/self_update.rs`、`crates/track-core/src/self_update_tests.rs`

**Interfaces:**
- Consumes: Task 3 の `staging_dir`・`staged_app`
- `pub fn retired_app(app: &Path) -> PathBuf` — `staging_dir(app)/Track-old.app`（Task 1 の結果で退避先を変えた場合はそれに合わせる）
- `pub fn swap(app: &Path) -> Result<(), String>` — `staged_app` がなければエラー。`app` → `retired_app` へ `rename`、`staged_app` → `app` へ `rename`。2 手目が失敗したら `retired_app` → `app` へ戻してからエラーを返す。コピーはしない（同じフォルダの中の `rename` だけ）。
- `pub fn clean_up(app: &Path)` — `staging_dir(app)` があれば消す。失敗しても何も返さない。

- [ ] テスト `swap_puts_the_new_app_in_place`：`app`（`8.0.0`）と用意済みの `9.0.0` → `Ok`。`app` の場所の版が `9.0.0`、`retired_app` が `8.0.0`。`clean_up` のあと `staging_dir` がなく、`app` は残る。
- [ ] テスト `swap_keeps_a_renamed_app_under_its_name`：`app` を `Track 2.app` という名前にして同じ流れ → `Track 2.app` が `9.0.0` になる。同じフォルダに `Track.app` はできない。
- [ ] テスト `swap_puts_the_old_app_back_when_it_fails`：`swap` の中身を `fn swap_with(app: &Path, rename: &dyn Fn(&Path, &Path) -> std::io::Result<()>) -> Result<(), String>`（非公開。`swap` は `std::fs::rename` を渡すだけ）にし、テストでは 2 回目の呼び出しだけ失敗する `rename` を渡す（1 回目と 3 回目は本物）→ `Err`、`app` は `8.0.0` のまま元の場所にあり、`check_bundle(app, "8.0.0")` が通る。用意した `9.0.0` は `staged_app` に残っている（もう一度「再起動」で試せる）。
- [ ] テスト `swap_without_a_prepared_app_changes_nothing`：`staging_dir` なしで `swap` → `Err`、`app` はそのまま。
- [ ] テスト `clean_up_removes_leftovers_only`：`staging_dir` に `Track-old.app` と `Track.app` がある → 消える。`staging_dir` がない → 何も起きない。同じフォルダの別のファイルは残る。
- [ ] `cargo test -p track-core self_update` が落ちるのを見る → 実装 → 通るのを見る。
- [ ] コミット：`feat(update): 用意した Track.app に入れ替える`

### Task 5: 窓を新しい流れにつなぎ、Homebrew の更新を消す

**Files:** Modify `crates/track-app/src/ui/update.rs`、`crates/track-app/src/main.rs`、`crates/track-app/src/app_tests.rs`、`crates/track-core/src/update.rs`、`crates/track-core/src/update_tests.rs`

**Interfaces:**
- Consumes: `self_update::{Blocked, blocked, download_and_prepare, swap, clean_up}`、`update::current_app_bundle`
- `UpdateSource` に `pub blocked: Option<Blocked>` を足す（Mac の案内の一文を選ぶ。Windows と見本では `None` でよい）。`self_update: bool` は残す。
- `preview_source(version, self_update)` の形は変えない（`blocked` は `None`）。

消すもの（`update.rs`）：`HOMEBREW_TRACK_CASK`、`XATTR`、`homebrew_executable`、`CASKROOMS`、`installed_by_homebrew`、`parse_brew_cask_version`、`installed_track_version`、`remove_quarantine`、`run_homebrew_update` と、`update_tests.rs` のそれらのテスト・`script` ヘルパー（ほかで使っていなければ）。冒頭の説明も書き直す。`QUARANTINE_COMMAND` は残す。

`UpdateSource::real()` の Mac 側：
- `install`：`dev()?` → `current_app_bundle()`（なければ「Track.appのインストール先を確認できません。」）→ `download_and_prepare(release, &app)`
- `finish`：`dev()?` → `swap(&app)?` → `Ok(AfterUpdate::Restart)`
- `self_update`：`blocked(current_app_bundle().as_deref()).is_none()`、`blocked` にその値

文言（Mac）：
- `TEXTS.updating`：「ダウンロードしている間も、Track はそのまま使えます。」
- `TEXTS.done_heading`：「の準備ができました」
- `TEXTS.done`：「「再起動」で新しいバージョンに入れ替えて開き直します。記録と設定はそのまま引き継がれます。」
- `download_help` の 1 行目を `blocked` で選ぶ（2 行目以降とボタンは今のまま）：
  - `RunFromElsewhere`：「Track をアプリケーションフォルダに移してから開き直すと、ここからアップデートできます。今すぐ入れ替えるには、リリースのページから DMG をダウンロードしてください。」
  - `NotWritable`：「Track.app のあるフォルダに書き込めないため、ここからはアップデートできません。リリースのページから DMG をダウンロードし、Track.app を入れ替えてください。」
  - それ以外（`NotAnApp`・`None`）：「ここからはアップデートできません。リリースのページから DMG をダウンロードし、Track.app を入れ替えてください。」
- コメントと doc の「Homebrew」を今の作りに合わせて直す。

起動時の片付け（`main.rs`）：Mac で、窓を開く前に `if let Some(app) = current_app_bundle() { self_update::clean_up(&app) }`。

- [ ] `app_tests.rs`：`open_update_from` の `UpdateSource` に `blocked` を渡せるようにする。`update_window_guides_a_download_when_not_from_homebrew` を `update_window_guides_a_download_when_it_cannot_replace_itself` に改名し、`blocked: Some(Blocked::NotWritable)` で今と同じことを確かめる。
- [ ] テストを足す `update_window_says_to_move_track_when_run_from_the_dmg`（Mac だけ）：`blocked: Some(Blocked::RunFromElsewhere)`、`self_update: false` → `update-download-help` があり、`update-install` がなく、`update-download` がある。案内の 1 行目に `debug_selector`（`update-help-move`）を付け、それがあることを確かめる。
- [ ] テストを足す `a_failed_swap_keeps_the_window_open_with_the_reason`：`finish` が `Err("入れ替えられませんでした。")` を返す見本で「アップデート」→「再起動」→ `update-error` が出て、`update-install`（もう一度）がある。
- [ ] `update_window_explains_a_failure` の文面から Homebrew を外す（例：「ダウンロードしたファイルが壊れています。」）。
- [ ] `cargo test --workspace` が通る。`grep -rni 'brew' crates/` に、更新に関わるものが残っていない（`ai/process.rs` の PATH の話など、更新と関係ないものは残す。残したものを PR の説明に書く）。
- [ ] `cargo clippy --workspace --all-targets` と `cargo clippy --workspace --all-targets --features track-core/real-data` が警告ゼロ。
- [ ] `cargo build -p track-app` のあと、`TRACK_DATA_DIR="$HOME/.track-gpui" TRACK_GPUI_UPDATE_PREVIEW=9.9.9 cargo run` で窓を開き、「アップデート」→「準備ができました」→ 文言を目で見る（`scripts/winshot.sh` で撮る）。`TRACK_GPUI_UPDATE_DOWNLOAD=1` も付けて案内を見る。
- [ ] コミット：`feat(update): Mac 版も Track が自分で入れ替える。Homebrew での更新をやめる`

### Task 6: DMG を決まった名前でも Release に載せる

**Files:** Modify `scripts/release.sh`

- [ ] `scripts/package.sh` のあと、`cp "$DMG" "$OUT/Track.dmg"` し、`gh release create` に `"$OUT/Track.dmg"` を足す（zip と、版の入った DMG は今のまま）。冒頭の説明に `Track.dmg`（サイトと README のボタンの行き先）を 1 行足す。cask の説明はまだ消さない（Task 9）。
- [ ] `bash -n scripts/release.sh` が通る。`shellcheck` があれば警告が増えていないこと。公開はしない。
- [ ] コミット：`build(release): DMG を Track.dmg の名前でも載せる`

### Task 7: README とサイトを DMG の入口に書き換える

**Files:** Modify `README.md`、`site/index.html`

ダウンロードの行き先はどちらも `https://github.com/nemooon/track/releases/latest/download/Track.dmg`。

README
- [ ] Homebrew のバッジを消す。「必要なもの」から Homebrew を消す。
- [ ] 「インストール」：Track.dmg をダウンロード（上のリンク）→ 開いて Track をアプリケーションフォルダへドラッグ → 初回に止められたら `xattr -dr com.apple.quarantine /Applications/Track.app`（今の説明と同じ。または「システム設定 → プライバシーとセキュリティ」で「このまま開く」）。
- [ ] 「アップデート」：「…」メニュー →「アップデートを確認…」で、その場で新しい版に入れ替わる、だけにする。`brew upgrade` と `xattr` の手順は消す。書き込めない場所に置いているときなどは窓が手順を案内する、と 1 文。
- [ ] 「アンインストール」：Track.app をゴミ箱へ。記録（`~/.track`）の 1 文はそのまま。
- [ ] 「Homebrew で入れた方へ」を足す（3 点）：そのまま使い続けられ、次からの更新はアプリの中からになる／「Homebrew にはまだ反映されていません」と出たら Track を開き直す／`brew uninstall --cask track` は Track.app ごと消す。

サイト
- [ ] 先頭の `div.cmd`（`#brew`）を「Mac 版をダウンロード」のボタン（`<a>`）に替える。「インストール」の節の見出し「Homebrew で 1 行」を「ダウンロードして、ドラッグするだけ」に替え、Mac のカードから Homebrew の文とコマンドを外してボタンと 2 行の手順にする。`xattr` の箱とコピーのボタンは残す。
- [ ] ボタンの見た目は今の `.cmd`・`.copy` の色と角丸に合わせ、新しい色を足さない。使わなくなった `data-copy="brew"`・`brew2` 向けの記述が残らないこと（コピーのスクリプトは `xattr` でまだ使う）。
- [ ] `grep -ni 'brew' README.md site/index.html` が「Homebrew で入れた方へ」の段だけを出す。サイトをブラウザで開き、ボタンと狭い幅での並びを見る。
- [ ] コミット：`docs: インストールとアップデートの案内を DMG とアプリ内の更新にする`

### Task 8: 開発向けの説明と、パッケージ版での通しの確認

**Files:** Modify `docs/DEVELOPMENT.md`、`CLAUDE.md`

- [ ] `DEVELOPMENT.md`「パッケージとリリース」：Mac のアップデートの仕組みを 1 項で書く（zip を取る → `digest` と照らす → `ditto` で `.Track-update` に展開 → 署名・版・ID を確かめる →「再起動」で入れ替え → 次の起動で片付け。入れ替えられない 3 つの場合）。`release.sh` の行に `Track.dmg` を足す。cask の一言はまだ残す（Task 9）。
- [ ] `DEVELOPMENT.md` に「アプリからの更新を手元で試す」の Mac 版を足す：一つ先の版で `package.sh` → `Track-<版>.zip` を `ditto -c -k --sequesterRsrc --keepParent` で作る → `latest.json`（`tag_name`・`html_url`・`body`・`assets: [{"name":"Track-<版>.zip","digest":"sha256:<shasum -a 256 の値>"}]`）→ 今の版を `/Applications/TrackSpike/Track.app` に置き、`open --env TRACK_DATA_DIR="$HOME/.track-gpui" --env TRACK_UPDATE_LATEST_URL=file:///…/latest.json --env TRACK_UPDATE_DOWNLOAD_BASE=file:///… <そのアプリ>`。
- [ ] `CLAUDE.md`：`TRACK_GPUI_UPDATE_DOWNLOAD` の説明を「自分で入れ替えられないときの案内」に、`self_update.rs` の役割をコード配置か開発コマンドの該当行に 1 文で足す。
- [ ] 上の手順どおりに通しで試す（根本さんの `/Applications/Track.app` と `~/.track` には触れない）：「アップデート」→「準備ができました」→「再起動」で新しい版が開く。「…」→「Track について」の版が新しい。`/Applications/TrackSpike/` に `.Track-update` が残っていない。`~/.track-gpui` の記録がそのまま。
- [ ] 同じ環境で 2 つ試す：`latest.json` の `digest` を 1 文字変える →「アップデートできませんでした」と理由が出て、アプリは元の版のまま開ける。DMG を開いてその中の Track を直接起動 →「アプリケーションフォルダに移してから…」の案内が出る。
- [ ] `/Applications/TrackSpike` を消し、`Cargo.toml`・`Cargo.lock` の版が元どおりなのを `git status` で確かめる。
- [ ] `cargo test --workspace` と clippy 2 通りをもう一度。
- [ ] コミット：`docs(dev): Mac のアップデートの仕組みと試し方を書く`

ここまでで 1 回目の PR（`Closes #11`）。根本さんが main に入れたら、続けて版を上げてリリースする（サイトのボタンは `Track.dmg` が Release に載るまで 404 になるため）。

### Task 9: 2 回目 — cask の更新をやめる（1 回目の版を公開したあと、別の PR）

始める前に確かめる：1 回目の版の Release に `Track.dmg` と zip があり、`nemooon/homebrew-tap` の `Casks/track.rb` がその版になっている（`gh api repos/nemooon/homebrew-tap/contents/Casks/track.rb -q .content | base64 -d | grep version`）。

**Files:** Delete `.github/workflows/bump-cask.yml`、`packaging/homebrew/track.rb.template`（フォルダごと）。Modify `scripts/release.sh`、`docs/DEVELOPMENT.md`、`CLAUDE.md`

- [ ] 2 つのファイルを消す。`release.sh` の冒頭の説明、`DEVELOPMENT.md` の `release.sh` の行、`CLAUDE.md` の `release.sh` の行から cask の話を消す。
- [ ] `grep -rni 'cask\|brew\|TAP_GITHUB_TOKEN' --exclude-dir=target --exclude-dir=.git . ` が、README の「Homebrew で入れた方へ」と `docs/superpowers/`（過去の設計書）と、更新に関係のないコードだけを出す。
- [ ] `bash -n scripts/release.sh`。
- [ ] コミット：`ci: cask を更新するワークフローをやめる`
- [ ] PR の説明に、根本さんが手でやることを書く：リポジトリのシークレット `TAP_GITHUB_TOKEN` を消す。`nemooon/homebrew-tap` の `Casks/track.rb` に廃止の印（`deprecate! date: "<その日>", because: :discontinued` と、README への案内の `caveats`）を付ける。
