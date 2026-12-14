# Windows 版を Release に載せる流れを直す（小さな変更）

## 目的

v0.9.0 で、Windows 版のファイルが Release に載らなかった。`windows-release.yml` は Release の公開をきっかけに動き、公開済みの Release にあとからファイルを足す。リポジトリで immutable releases（公開した Release は変えられない）が有効なので、この「あとから足す」は必ず `HTTP 422` で失敗する。

もう一つ、Windows 版のアップデートは `releases/latest` の `Track-<版>-setup.exe` を取る（`track-core/src/update.rs`）。公開してから Windows のファイルが載るまでのあいだや、Mac 版だけの Release が最新のあいだは、Windows の更新が失敗する。

だから、**公開する時点で Mac と Windows のファイルが全部そろっている**ようにする。

## 決めたこと

- 両方そろわなければリリースしない。Windows のビルドが失敗したら、Mac 版も出さない（根本さんの判断）
- 案 B：先に Windows のファイルを作り、1 回の `gh release create` で 5 つのファイルを公開する（根本さんの判断）
- immutable releases は有効のままにする

## 作り方

- `windows-release.yml`
  - `release: published` のきっかけを外し、`workflow_dispatch` だけにする。入力はビルドするコミット（`ref`）
  - そのコミットを checkout してビルドし、zip とインストーラーを Actions の置き場（artifact）に上げる。Release には書き込まない
  - `permissions` を `contents: read` にする
- `scripts/release.sh`
  1. 今までの確かめ（未コミットなし・push 済み・同じタグの Release がない）
  2. Windows のワークフローを、`HEAD` のコミットを渡して呼び出し、その実行を見つける
  3. 待つあいだに、手元で `package.sh`（Mac 版）を回す
  4. Windows の実行が終わるのを待つ。失敗したら、何も公開せずに止める
  5. artifact を一時フォルダにダウンロードし、`Track-<版>-windows-x64.zip` と `Track-<版>-setup.exe` があることを確かめる
  6. Mac の 3 つと Windows の 2 つ、計 5 つを 1 回の `gh release create` で公開する
- 公開すると、今までどおり `bump-cask.yml` が動く（Task 9 で cask の更新をやめるまで）

## 私の判断

- `release.sh --dry-run` を足す。手順 6 の公開だけをせず、5 つのファイルがそろうところまで通す。Release を出さずに、この流れ全体を試せるようにするため
- 呼び出した実行は、呼ぶ直前の時刻より後にできた `workflow_dispatch` の実行のうち、渡したコミットのものを探して見つける。同時に 2 回リリースすることはない前提
- artifact は 7 日で消えるようにする（リリース用の受け渡しにしか使わない）
- `DEVELOPMENT.md`、`CLAUDE.md` の `release.sh` の行、`release.sh` 冒頭の説明を新しい流れに直す

## しないこと

- Mac 版だけを先に出す仕組み
- Mac 版のビルドを Actions に移すこと（Apple Intelligence のヘルパーに macOS 26 の SDK が要るため）
- Windows 版の署名
- README とサイトの「Windows 版（β版）は配布準備中」を外すこと。次の版を Windows 版付きで公開したあとに直す

## 確かめ方

- `bash -n scripts/release.sh`
- `release.sh --dry-run` を一度通す。Windows のワークフローが成功し、5 つのファイルが手元にそろい、Release ができていないこと
- Windows のビルドが失敗した場合に、何も公開されずに止まること（ワークフローを途中で止めて試す）
