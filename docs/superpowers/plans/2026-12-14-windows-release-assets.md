# Windows 版を Release に載せる流れを直す 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 公開する時点で Mac と Windows のファイル 5 つがそろった Release を、1 回の `gh release create` で出す。

**Architecture:** `windows-release.yml` は `release.sh` から `workflow_dispatch` で呼ばれ、渡されたコミットをビルドして artifact に置くだけにする。`release.sh` は Windows を呼び出してから手元で Mac をビルドし、artifact を受け取って 5 つを一度に公開する。

**Tech Stack:** bash（`scripts/release.sh`）、GitHub Actions（windows-latest、pwsh）、`gh` CLI

**Spec:** `docs/superpowers/specs/2026-12-14-windows-release-assets-design.md`

## Global Constraints

- 両方そろわなければリリースしない。どこで失敗しても `gh release create` まで進まない
- immutable releases は有効のまま。ワークフローは Release に書き込まない（`permissions: contents: read`）
- actions は今と同じく SHA で固定する（`actions/upload-artifact` も SHA ＋版のコメント）
- artifact の名前は `windows-<版>`、中身は `Track-<版>-windows-x64.zip` と `Track-<版>-setup.exe`、`retention-days: 7`
- 画面やログに出す文は日本語（既存の `release.sh` のエラー文に合わせる）

## Review Focus

1. Windows の実行が失敗・中止された → `release.sh` は 0 以外で終わり、`gh release view v<版>` は見つからない
2. 呼び出した実行が 60 秒たっても見つからない → 止まる（公開しない）
3. artifact に 2 つのうち 1 つしかない → 止まる
4. Mac の `package.sh` が失敗した → 止まる（Windows の実行は走り続けてよい。害はない）
5. 途中で Ctrl-C → 公開されず、一時フォルダは消える（`trap` を 1 つにまとめる）

---

### Task 1: Windows のワークフローを「呼ばれてビルドし、artifact に置く」だけにする

**Files:**
- Modify: `.github/workflows/windows-release.yml`

**Interfaces:**
- Produces: `gh workflow run windows-release.yml --ref <ブランチ> -f ref=<コミット SHA>` で動く。成功すると artifact `windows-<版>`（`<版>` はそのコミットの `Cargo.toml`）に 2 つのファイルを置く

- [ ] **Step 1:** `on:` を `workflow_dispatch` だけにし、入力を `ref`（説明「ビルドするコミット（release.sh が渡す）」、required）にする。`release: published` と `tag` 入力、`env.TAG` を消す。`permissions: contents: read`。冒頭の説明を新しい流れに書き直す
- [ ] **Step 2:** checkout の `ref:` を `${{ inputs.ref }}` にする
- [ ] **Step 3:** 「リリースに載せる」を消し、版を `Cargo.toml` から読む手順（pwsh、`$GITHUB_OUTPUT` に `version`）と、`actions/upload-artifact`（最新の v4 系の SHA で固定）で `name: windows-<版>`、`path` に 2 つのファイル、`if-no-files-found: error`、`retention-days: 7` を足す
- [ ] **Step 4:** 確かめる：push してから `gh workflow run windows-release.yml --ref windows-release-flow -f ref=$(git rev-parse HEAD)` → 実行が success、`gh api repos/nemooon/track/actions/runs/<id>/artifacts --jq '.artifacts[].name'` が `windows-0.9.0`、`gh run download <id> -n windows-0.9.0 -D <一時フォルダ>` で 2 つのファイルが落ちる
- [ ] **Step 5:** コミット `ci(windows): Windows 版は release.sh から呼ばれてビルドし、artifact に置くだけにする`

### Task 2: `release.sh` が Windows を待って 5 つを一度に公開する

**Files:**
- Modify: `scripts/release.sh`、`docs/DEVELOPMENT.md`（「パッケージとリリース」の `release.sh` の行）、`CLAUDE.md`（`scripts/release.sh` の行）

**Interfaces:**
- Consumes: Task 1 の `workflow_dispatch` 入力 `ref` と artifact `windows-<版>`
- Produces: `scripts/release.sh [--dry-run] [ノート.md]`

- [ ] **Step 1:** 引数：`--dry-run` を受け付ける（ノートの前後どちらでも）。dry-run でも「未コミットなし・push 済み」の確かめはする。「同じタグの Release がある」は、dry-run では「警告: …（dry-run なので続けます）」にして続ける（今の版のままで流れを試せるように）
- [ ] **Step 2:** 一時フォルダを `mktemp -d` で作り、ノートの `BODY` と合わせて `trap` 1 つで消す
- [ ] **Step 3:** Windows を呼ぶ：呼ぶ直前の UTC 時刻を控え、`gh workflow run windows-release.yml --ref "$(git rev-parse --abbrev-ref HEAD)" -f ref="$SHA"`。その後 2 秒おきに最大 60 秒、`gh run list --workflow windows-release.yml --event workflow_dispatch --json databaseId,createdAt,headSha` から `createdAt` が控えた時刻以降のものを探し（呼んだブランチの先頭は `$SHA` と同じなので `headSha == $SHA` も見る）、見つからなければ「エラー: Windows のビルドの実行が見つかりません。」で止める。見つけたら実行の URL を出す
- [ ] **Step 4:** `scripts/package.sh`、zip、`Track.dmg` のコピー（今と同じ）
- [ ] **Step 5:** `gh run watch "$RUN_ID" --exit-status`。失敗したら「エラー: Windows のビルドが失敗しました。何も公開していません: <URL>」で止める
- [ ] **Step 6:** `gh run download "$RUN_ID" -n "windows-${VERSION}" -D "$TMP"`、`Track-${VERSION}-windows-x64.zip` と `Track-${VERSION}-setup.exe` の両方があるか確かめる。ないものがあれば名前を出して止める
- [ ] **Step 7:** `--dry-run` なら、5 つのファイルのパスと大きさを出して「dry-run のため公開していません」で終わる。そうでなければ 5 つを `gh release create` に渡す（タイトル・ノート・`--target` は今のまま）
- [ ] **Step 8:** 冒頭の説明、`DEVELOPMENT.md`、`CLAUDE.md` を新しい流れ（Windows を Actions で作って一緒に載せる、`--dry-run`、Windows が失敗したら出さない）に直す
- [ ] **Step 9:** 確かめる
  - `bash -n scripts/release.sh`、`shellcheck scripts/release.sh`（入っていれば）
  - push してから `scripts/release.sh --dry-run`（版は 0.9.0 のまま）：警告が出て続き、Windows の実行が success、5 つのファイルのパスと大きさが出る。`gh release list` が増えていない
  - Review Focus 1：dry-run 中に Windows の実行を `gh run cancel` → 「Windows のビルドが失敗しました」で止まる
- [ ] **Step 10:** コミット `build(release): Windows 版を先に作り、Mac 版と一緒に 1 回で公開する`

### 仕上げ

- [ ] `.github/workflows/` と `scripts/release.sh` の差分を見直し、PR を作る（`Closes` なし）。PR に dry-run の結果（実行の URL、5 つのファイル名と大きさ）を書く
