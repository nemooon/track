# Mac の更新を DMG から行い、Release のファイル名を版なしにそろえる 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 0.9.1 から Release に載せるのを `Track.dmg` と `Track-setup.exe` の 2 つだけにし、Mac のアプリ内更新は `Track.dmg` から行う。

**Architecture:** `track-core` の更新は zip の代わりに `Track.dmg` を落とし、ハッシュを照らしてから `.Track-update/mnt` に読み取り専用でマウントし、`Track.app` を写して外す。パッケージ・リリースのスクリプトとワークフローは版なしの 2 つだけを作って載せ、Homebrew の cask の自動更新はやめる。

**Tech Stack:** Rust（track-core / track-app）、`hdiutil`・`ditto`、bash、PowerShell、Inno Setup、GitHub Actions

**Spec:** `docs/superpowers/specs/2026-12-14-dmg-update-and-asset-names-design.md`

## Global Constraints

- Release のファイル名：`Track.dmg`（Mac）、`Track-setup.exe`（Windows）。Mac の zip と Windows の zip は作らない・載せない
- DMG のボリューム名は `Track <版>` のまま
- マウント先は `.Track-update/mnt`（`/Volumes` には出さない：`-nobrowse -readonly -noautoopen -mountpoint`）
- `cargo clippy --workspace --all-targets` と `--features track-core/real-data` 付きで警告ゼロ。色は `Palette` から（UI の文の変更のみ）
- 画面に出る文は日本語。開発版は `~/.track-gpui` だけを触る
- Windows 版は「配布準備中」のまま（0.9.1 を公開したあとに外す）

## Review Focus

1. 準備の途中でアプリが落ち、`.Track-update/mnt` がマウントされたまま残った → 次の準備・起動の片付けで外してから消す（Task 1 のテスト `clean_up_detaches_a_leftover_mount`）
2. ダウンロードしたのが DMG でない（GitHub の 404 の HTML など） → エラーで止まり、何もマウントされない（Task 1 の `prepare_refuses_a_file_that_is_not_a_dmg`）
3. DMG の一番上に `Track.app` がない → エラーで止まり、マウントは外れている（Task 1 の `prepare_refuses_a_dmg_without_track_app`）
4. `hdiutil detach` が「使用中」で失敗 → `-force` でもう一度（テストしにくいのでレビューで見る）
5. 0.9.0 で「アップデート」を押す → zip がないのでダウンロードに失敗する。仕様どおり（リリースノートで手で入れ直すよう案内する）

---

### Task 1: Mac の更新を `Track.dmg` から行う

**Files:**
- Modify: `crates/track-core/src/update.rs`（ファイル名と URL、ダウンロード）
- Modify: `crates/track-core/src/self_update.rs`（`unpack`、`clear_staging`、冒頭の説明）
- Modify: `crates/track-core/src/update_tests.rs`、`crates/track-core/src/self_update_tests.rs`
- Modify: `crates/track-app/src/ui/update.rs:328`（Windows の zip の案内）

**Interfaces:**
- Produces（`update.rs`、zip の関数を置き換える）：
  - `pub const DMG_NAME: &str = "Track.dmg";`
  - `pub fn dmg_digest(release: &Release) -> Option<&str>` — `DMG_NAME` の asset のハッシュ
  - `pub fn dmg_url(version: &str) -> String` — `release_file_url(version, DMG_NAME)`
  - `pub(crate) fn dmg_download_path(version: &str) -> PathBuf` — 一時フォルダの `Track-{version}-{pid}.dmg`
  - `pub fn download_dmg(version: &str) -> Result<PathBuf, String>` — 途中は `.dmg.part`
  - `installer_url(version)` は `releases/download/v{version}/Track-setup.exe`（`installer_download_path` は今のまま）
- Produces（`self_update.rs`）：`pub fn prepare(app: &Path, version: &str, digest: &str, dmg: &Path) -> Result<(), String>`（引数名だけ変わる）、`fn mount_point(app: &Path) -> PathBuf`（`staging_dir(app).join("mnt")`）

- [ ] **Step 1: テストを直す・足す（`update_tests.rs`）**
  - `installer_url("0.9.0") == "https://github.com/nemooon/track/releases/download/v0.9.0/Track-setup.exe"`
  - 既存の asset のテストを `{"name":"Track.dmg","digest":"sha256:ABCD"},{"name":"Track-0.9.0.zip"}` に → `dmg_digest == Some("abcd")`。`Track.dmg` がない・`digest` がない → `None`
  - `dmg_url("0.9.0") == ".../releases/download/v0.9.0/Track.dmg"`
- [ ] **Step 2: テストを直す・足す（`self_update_tests.rs`）**
  - `release_zip` を `release_dmg(dir, version, id) -> (PathBuf, String)` に：`fake_app` を空のフォルダに置き、`hdiutil create -quiet -volname "Track {version}" -srcfolder <そのフォルダ> -format UDZO <dir>/Track-{version}-{id}.dmg`
  - 既存の `prepare_*` と `app_with_prepared` などは `release_dmg` を使う。`prepare_refuses_a_file_that_is_not_a_zip` は `…_not_a_dmg` に改名（中身の HTML はそのまま、`.dmg` の名前）
  - どの `prepare` の後でも `!mount_point(&app).exists()` と、`hdiutil info` の出力にその場所がないこと（ヘルパー `assert_not_mounted(&app)`）
  - 新：`prepare_refuses_a_dmg_without_track_app` — `Other.app` だけを入れた DMG → `Err`、`assert_not_mounted`、`!staged_app(&app).exists()`
  - 新：`clean_up_detaches_a_leftover_mount` — `release_dmg` の DMG を `hdiutil attach -nobrowse -readonly -noautoopen -mountpoint <mount_point(&app)>` で手で付ける → `clean_up(&app)` → `assert_not_mounted`、`!staging_dir(&app).exists()`
  - `nothing_overlaps_an_update_being_prepared` は `Asset { name: DMG_NAME.into(), … }` と `dmg_download_path`
- [ ] **Step 3: 落ちることを確かめる**
  Run: `cargo test -p track-core update 2>&1 | tail -20`
  Expected: コンパイルエラー（`dmg_digest` などがない）
- [ ] **Step 4: 実装する**
  - `update.rs`：上の Interfaces どおりに zip の関数を置き換え、冒頭の説明の「Mac zip」を「Mac の DMG」に
  - `self_update.rs` の `unpack`：ハッシュ → `clear_staging` → `mount_point` を作る → `hdiutil attach`（失敗は「ダウンロードしたファイルを開けませんでした。」＋`command_error`）→ `<mnt>/Track.app` がなければエラー（「ダウンロードしたファイルに Track.app がありません。」）→ `ditto <mnt>/Track.app <staged_app>` → 成否にかかわらず `detach(mnt)` → `check_bundle`
  - `fn detach(mount: &Path)`：`hdiutil detach -quiet <mount>`、失敗したら `-force` を付けてもう一度。結果は捨てる
  - `clear_staging`：中を消す前に、`mount_point` がマウントされていれば `detach`（マウントされているかは `mount_point` の `st_dev` が `staging_dir` と違うかで見る。`std::os::unix::fs::MetadataExt::dev`）
  - `download_and_prepare`：`dmg_digest`・`download_dmg`
  - `HDIUTIL: &str = "/usr/bin/hdiutil"`
  - `track-app/src/ui/update.rs:328`：「zip から入れた Track は、ここからはアップデートできません。インストーラー（Track-setup.exe）で入れ直してください（以後はここからアップデートできます）。」
- [ ] **Step 5: 通ることを確かめる**
  Run: `cargo test --workspace 2>&1 | grep -E '^test result|FAILED|panicked'`
  Expected: すべて `ok`、失敗 0
  Run: `cargo clippy --workspace --all-targets 2>&1 | tail -3` と `cargo clippy --workspace --all-targets --features track-core/real-data 2>&1 | tail -3`
  Expected: 警告なし
- [ ] **Step 6: コミット** `feat(update): Mac の更新を Track.dmg から行う`

### Task 2: 版なしの 2 つだけを作って載せ、cask の自動更新をやめる

**Files:**
- Modify: `scripts/package.sh`（`DMG="$OUT/Track.dmg"`）
- Modify: `scripts/package-windows.ps1`（Windows の zip を作らない。説明の 2 行目を消す）、`packaging/windows/track.iss`（`OutputBaseFilename=Track-setup`）
- Modify: `.github/workflows/windows-release.yml`（artifact の `path` を `target/package/Track-setup.exe` だけに。冒頭の説明）
- Modify: `scripts/release.sh`（Mac の zip を作らない。`ASSETS=("$OUT/Track.dmg" "$TMP/Track-setup.exe")`。冒頭の説明から zip・cask を消す。Windows のファイルの確かめは `Track-setup.exe` だけ）
- Delete: `.github/workflows/bump-cask.yml`、`packaging/homebrew/`

**Interfaces:**
- Consumes: Task 1 の `DMG_NAME`（`Track.dmg`）と `Track-setup.exe` の名前（同じ文字列をスクリプト側でも使う）

- [ ] **Step 1:** 上のとおり直し、消す
- [ ] **Step 2: 確かめる**
  Run: `bash -n scripts/release.sh scripts/package.sh && git grep -n 'Track_\|Track-\$\|Track-<版>\|windows-x64\|bump-cask\|TAP_GITHUB_TOKEN' -- scripts .github packaging`
  Expected: 何も出ない
  Run（push してから）: `scripts/release.sh --dry-run`
  Expected: 「警告: … v0.9.0 …」のあと Windows の実行が success、`target/package/Track.dmg` と `…/Track-setup.exe` の 2 行が出て「dry-run のため公開していません」。`gh release list` の数が変わらない
- [ ] **Step 3: コミット** `build(release): Release のファイルを Track.dmg と Track-setup.exe にし、cask の自動更新をやめる`

### Task 3: 説明を直す

**Files:**
- Modify: `README.md`（インストールのリンクはそのまま。Windows 版の項：zip の行を消し、インストーラーの名前を `Track-setup.exe` に。アップデートの節：「0.8.2 から上げる方へ」を「0.9.0 以前から上げる方へ」にし、どちらの入れ方でも `Track.dmg` を手でダウンロードして入れ替えると書く。「Homebrew で入れた方へ」：cask は 0.9.0 で止まること、今後は「アップデートを確認…」だけで更新できること、`brew uninstall --cask track` は Track.app ごと消すこと）
- Modify: `docs/DEVELOPMENT.md`（パッケージとリリースの説明、Mac のアップデートの仕組み（zip → DMG のマウント）、「アプリからの更新を手元で試す」の手順を DMG に読み替え（`latest.json` の asset 名は `Track.dmg`）、Windows の項のファイル名と zip）
- Modify: `CLAUDE.md`（`self_update.rs` の説明の「リリースの zip」→「リリースの `Track.dmg`」、`release.sh` の行から cask）

- [ ] **Step 1:** 上のとおり直す
- [ ] **Step 2: 確かめる**
  Run: `git grep -n 'Track_\|Track-<版>\|Track-0\.\|windows-x64\|cask\|Track-.*\.zip' -- README.md CLAUDE.md docs/DEVELOPMENT.md site`
  Expected: README の「Homebrew で入れた方へ」の `brew uninstall --cask` の行と、`DEVELOPMENT.md` の歴史の説明（あれば）だけ
- [ ] **Step 3: コミット** `docs: Release のファイル名と DMG からの更新に合わせて説明を直す`

### 仕上げ

- [ ] PR を作る。PR の説明に、根本さんが手でやること（リポジトリのシークレット `TAP_GITHUB_TOKEN` を消す。`nemooon/homebrew-tap` の `Casks/track.rb` に `deprecate! date: "<その日>", because: :discontinued` と README への案内の `caveats` を付ける）と、0.9.0 の人は手で入れ直すことを書く
- [ ] パッケージ版で更新を通しで試す（`DEVELOPMENT.md` の手順、`launchctl setenv` を使う）のは、本物の Track にも値が付くので、根本さんに確かめてから行う
