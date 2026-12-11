# 会話からの候補（1・2段目）Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** AI との会話ログから未登録の稼働を見つけ、カレンダーに候補として出し、押して開いて登録・捨てるができるようにする（名前付けの AI と自動登録は含まない）。

**Architecture:** 会話ログの読み取り（ファイル I/O）は `track-core` の `LogScanner` が受け持ち、アプリは裏のスレッドで呼ぶ。配分は DB も時計も使わない純粋な関数。閉じた集まりの配分は DB に保存して以後は変えず、登録は今ある `create_ai_entry` を通す。カレンダーは `AppState` が持つ候補の一覧を、稼働と同じ列に薄い枠で描く。

**Tech Stack:** Rust、GPUI（gpui-pre）+ gpui-component、SQLite（rusqlite）、serde_json、chrono。

**Spec:** `docs/superpowers/specs/2026-12-02-conversation-candidates-design.md`（この計画は「作る順番」の 1 と 2 だけを扱う。3 の名前付けと 4 の自動登録は、2 を使ってみてから別の計画にする）

## Global Constraints

- 開発版は `~/.track-gpui` のコピー DB だけに書く。会話ログ（`~/.claude`・`~/.codex`）は読むだけ。本物の `~/.track` には触れない
- 色は `ui/theme.rs` の `Palette` を意味の名前で引く。生の色は書かない（テストで確かめている）
- UI のテストは GPUI の TestAppContext で、`debug_selector` を付けた要素の位置を確かめる（`src/testing.rs`）
- 確認や選択は押した部品からのポップオーバーか、今ある編集のダイアログで出す。行の下に開く UI は作らない
- 画面に出る文はすべて日本語。言葉は「工数」ではなく「稼働」
- 会話ログの読み取りで DB スレッド（`DataClient::call`）や画面を止めない。ファイルを読む処理は DB スレッドの外で行う
- 区切りは15分単位、会話の途切れは30分（`--idle-minutes` の既定値と同じ）
- `cargo clippy --workspace --all-targets` の警告ゼロを保つ（`--features track-core/real-data` を付けた形でも）
- コミットの文は日本語で、既存の形（`feat(calendar): …`、`fix(core): …`）に合わせる

言葉の決め（設計書と同じ）：

- **区間**：1本の会話が30分以上あかずに続いた時間帯
- **集まり**：重なりで互いにつながった区間のひとまとまり（1本だけでも集まり）。含まれる区間がすべて閉じたら「閉じた集まり」
- **かたまり**：集まりの中で、2本以上が同時に動いている途切れない時間帯。配分はかたまりごとに行う
- **候補**：配分のあと、カレンダーに出る1つの枠

## Review Focus

1. 同じ会話が複数のファイルに分かれている（再開・アーカイブ）→ 1本の会話として数え、区間が二重にならない
2. 閉じた集まりを保存したあとで、同じ時間帯のログが遅れて現れる（別の機械から同期されたファイルなど）→ 保存済みの候補は動かず、新しい区間は残った時間にだけ配られる
3. 候補を登録しようとしたとき、その時間に手で入れた稼働がすでにある → 重なりのエラーを編集のダイアログに出し、候補は残る
4. 作業フォルダのないログ、Windows 形式の区切り（`\`）のフォルダ → 落ちずに、フォルダ名は最後の部分を出す
5. 日付をまたぐ区間 → 日で切れ、どちらの日の候補も合計が合う

---

### Task 1: 自動実行の会話を外し、自分の発言を数える

**Files:**
- Modify: `crates/track-core/src/prepare/mod.rs`
- Test: `crates/track-core/src/prepare/prepare_tests.rs`

**Interfaces:**
- Produces:
  - `pub fn is_automated(source: Source, records: &[Value]) -> bool`
  - `pub fn is_user_utterance(source: Source, item: &Value) -> bool`
  - `pub fn session_title(records: &[Value]) -> Option<String>`（Claude Code の `customTitle` の最後の空でない値）
  - `DailySession` に `pub times: Vec<i64>`（その日の時刻、昇順）、`pub user_times: Vec<i64>`、`pub title: Option<String>` を足す
  - `collect_daily_sessions` は自動実行の会話を返さない（スキルの `prepare` にも効く）

- [ ] **Step 1: 失敗するテストを書く**

```rust
#[test]
fn automated_sessions_are_recognised() {
    let codex = |extra: Value| vec![json!({"type": "session_meta", "payload": extra})];
    assert!(is_automated(Source::Codex, &codex(json!({"id": "a", "thread_source": "automation", "source": "vscode"}))));
    assert!(is_automated(Source::Codex, &codex(json!({"id": "a", "thread_source": "user", "source": "exec"}))));
    assert!(!is_automated(Source::Codex, &codex(json!({"id": "a", "thread_source": "user", "source": "vscode"}))));
    assert!(!is_automated(Source::Codex, &codex(json!({"id": "a"}))));
    assert!(is_automated(Source::Claude, &[json!({"type": "user", "entrypoint": "sdk-cli"})]));
    assert!(!is_automated(Source::Claude, &[json!({"type": "user", "entrypoint": "claude-desktop"})]));
    assert!(!is_automated(Source::Claude, &[json!({"type": "user"})]));
}

#[test]
fn user_utterances_are_counted_in_both_codex_shapes_and_claude() {
    let yes = |s, v: Value| assert!(is_user_utterance(s, &v), "{v}");
    let no = |s, v: Value| assert!(!is_user_utterance(s, &v), "{v}");
    yes(Source::Codex, json!({"type": "event_msg", "payload": {"type": "user_message", "message": "直して"}}));
    yes(Source::Codex, json!({"type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "直して"}]}}));
    no(Source::Codex, json!({"type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "<environment_context>…"}]}}));
    no(Source::Codex, json!({"type": "response_item", "payload": {"type": "message", "role": "developer", "content": [{"type": "input_text", "text": "x"}]}}));
    yes(Source::Claude, json!({"type": "user", "message": {"content": "直して"}}));
    yes(Source::Claude, json!({"type": "user", "message": {"content": [{"type": "text", "text": "直して"}]}}));
    no(Source::Claude, json!({"type": "user", "message": {"content": [{"type": "tool_result", "content": "ok"}]}}));
    no(Source::Claude, json!({"type": "user", "message": {"content": "<command-name>/track</command-name>"}}));
    no(Source::Claude, json!({"type": "user", "isMeta": true, "message": {"content": "x"}}));
    no(Source::Claude, json!({"type": "user", "isSidechain": true, "message": {"content": "x"}}));
    no(Source::Claude, json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "はい"}]}}));
}

#[test]
fn collect_skips_automated_sessions_and_carries_times_and_title() {
    // codex 側に automation の会話、claude 側に題つきの会話（発言1回・AI 1回）を置く。
    // collect_daily_sessions(&env, &[Source::Codex, Source::Claude], "2026-10-01", 30) の結果:
    //   sessions.len() == 1、source == Claude、title == Some("題")、
    //   times == [stamp("10:00"), stamp("10:05")]、user_times == [stamp("10:00")]
}
```

3つめは、上のコメントのとおりの値で、このファイルの `fixture`・`env_with` と同じ形でログを作って書く。

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p track-core prepare`
Expected: FAIL（`is_automated` が見つからない）

- [ ] **Step 3: 実装する**

- `is_automated`：Codex は `session_meta` の `payload.thread_source == "automation"` か `payload.source == "exec"`（`source` が文字列のときだけ見る）。Claude Code は、どれかの行の `entrypoint == "sdk-cli"`
- `is_user_utterance`：テストのとおり。文は前後の空白を除き、空・`<` 始まり・`Caveat:` 始まりは数えない
- `collect_daily_sessions`：今あるサブエージェントの除外の隣で `is_automated` なら読み飛ばす。同じ会話の2つめ以降のファイルでは `times`・`user_times` を足し合わせ、最後に昇順にして重複を除く

- [ ] **Step 4: 通ることを確かめる**

Run: `cargo test -p track-core`
Expected: PASS（既存の `prepare` のテストも通る）

- [ ] **Step 5: コミット**

```bash
git add crates/track-core/src/prepare
git commit -m "feat(core): 自動実行の会話を候補から外し、自分の発言を数える"
```

---

### Task 2: 重なった時間を配分する

**Files:**
- Create: `crates/track-core/src/candidates/mod.rs`、`crates/track-core/src/candidates/allocate.rs`、`crates/track-core/src/candidates/allocate_tests.rs`
- Modify: `crates/track-core/src/lib.rs`（`pub mod candidates;`）

**Interfaces:**
- Consumes: `prepare::{Interval, QUARTER_MS}`
- Produces:

```rust
/// One conversation's remaining time on a day. `windows` are 15-minute aligned and do not overlap each other.
pub struct AllocInput { pub windows: Vec<Interval>, pub user_times: Vec<i64> }
/// A candidate: `session` indexes the input slice; `window` indexes that session's `windows`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slice { pub session: usize, pub window: usize, pub start: i64, pub end: i64 }
/// Windows joined by overlap; `members` are (session, window).
pub struct Group { pub members: Vec<(usize, usize)>, pub slices: Vec<Slice> }
pub fn allocate(sessions: &[AllocInput]) -> Vec<Group>
```

- 入力の並びは「会話が始まった順」。同点は並びの早いほうが先
- 返す `Group` は始まりの早い順。`slices` は始まりの早い順で、同じ会話・同じ区間の隣り合う15分は1つにまとめる

- [ ] **Step 1: 失敗するテストを書く**

時刻は分で書けるように、テストの中で `fn iv(a: i64, b: i64) -> Interval`（分 → ミリ秒）と `fn at(m: i64) -> i64` を用意する。各テストは「会話ごとの合計（分）」と、必要なら枠の並びを確かめる。

```rust
#[test] fn alone_keeps_its_time()            // A 60-120、発言なし → A [60-120]、Group 1つ
#[test] fn two_speakers_split_evenly()       // A 0-120 発言@70、B 60-180 発言@80 → 重なり 60-120 を A 60-90・B 90-120。A [0-90]、B [90-180]
#[test] fn silent_session_gets_nothing()     // A 0-120 発言@70、B 60-120 発言なし → A 120分、B 0分（slices に B がない）
#[test] fn nobody_spoke_splits_evenly()      // A 0-60、B 0-60、どちらも発言なし → A 0-30、B 30-60
#[test] fn odd_quarter_goes_to_the_earlier() // A 0-45 発言@5、B 0-45 発言@10 → A 30分、B 15分
#[test] fn share_is_capped_by_own_activity() // 重なり 0-120。A 0-120 発言@5、B 60-75 発言@65 → B 15分、A 105分
#[test] fn leftover_goes_to_silent_sessions()// 重なり 0-60。A 0-15 発言@5、B 0-60 発言なし → A 15分、B 45分
#[test] fn many_way_overlap_keeps_every_speaker() // 0-105 に発言のある6本（始まりを15分ずつずらす）→ 6本とも15分以上、合計105分
#[test] fn nested_overlap_returns_two_pieces()    // A 0-240 発言@10・@200、B 60-120 発言@70 → A [0-90]・[120-240]、B [90-120]
#[test] fn chained_windows_form_one_group()       // A 0-60、B 45-120、C 105-180 → Group 1つ、members 3つ
#[test] fn separate_windows_form_separate_groups()// A 0-60、B 120-180 → Group 2つ
#[test] fn total_equals_union()                   // 上のどの入力でも、slices の合計 == 区間の和集合の長さ
```

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p track-core allocate`
Expected: FAIL（`allocate` が見つからない）

- [ ] **Step 3: `allocate` を実装する**

署名とテストだけでは決まらない手順：

1. 全区間を15分の枠に割り、枠ごとに動いている（会話, 区間）を集める
2. 重なりでつながった区間を `Group` にまとめる（区間どうしが1枠でも重なればつながる。触れているだけはつながらない）
3. 1本だけの枠は、その会話のものにする
4. 2本以上が動く枠が途切れずに続く範囲を「かたまり」にする。かたまりごとに：
   - 各会話の上限 = そのかたまりの中でその会話が動いていた枠の数
   - 発言のあった会話 = `user_times` がかたまりの範囲 `[始まり, 終わり)` に1つでもある会話。1本もなければ全部の会話
   - 枠を1つずつ、「上限に達していない発言ありの会話のうち、もらった数が最も少ないもの（同数なら並びの早いもの）」に配る。発言ありが全員上限に達したら、同じ規則で発言なしの会話に配る
   - 配った数が決まったら、並びの早い会話から順に、かたまりの頭から枠を割り当てる
5. 同じ（会話, 区間）の隣り合う枠をまとめて `Slice` にする

- [ ] **Step 4: 通ることを確かめる**

Run: `cargo test -p track-core allocate`
Expected: PASS

- [ ] **Step 5: コミット**

```bash
git add crates/track-core/src/candidates crates/track-core/src/lib.rs
git commit -m "feat(core): 重なった会話の時間を、発言のあった会話に等分する"
```

---

### Task 3: 候補を保存する表と、フォルダとプロジェクトの対応

**Files:**
- Create: `database/migrations/0018_candidates.sql`、`crates/track-core/src/repo/candidates.rs`、`crates/track-core/src/repo/candidates_tests.rs`
- Modify: `crates/track-core/src/migrate.rs`（`MIGRATIONS` に足す）、`crates/track-core/src/repo/mod.rs`、`crates/track-core/src/model.rs`

**Interfaces:**
- Produces（`model.rs`）:

```rust
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    /// `None` while the group is still open (shown as 作業中, cannot be registered).
    pub id: Option<String>,
    pub source: String,              // "codex" | "claude"
    pub session_id: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub folder: Option<String>,      // normalised folder (see normalize_folder)
    pub provisional_title: Option<String>,
    /// The project last registered from this folder. `None` = no mapping yet.
    pub project: Option<FolderProject>,
}
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum FolderProject { NoProject, Project(String) }
```

- Produces（`repo/candidates.rs`）:

```rust
pub fn normalize_folder(cwd: &str) -> String
pub fn folder_label(folder: &str) -> String            // last path component, `/` or `\`
impl Db {
    pub fn folder_project(&self, folder: &str) -> Result<Option<FolderProject>>;
    pub fn set_folder_project(&mut self, folder: &str, project_id: Option<&str>) -> Result<()>;
    /// Keys of the windows already saved that start inside [from, to).
    pub fn saved_windows(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<(String, String, DateTime<Utc>)>>; // (source, sessionId, windowStart)
    /// Every saved slice overlapping [from, to), whatever its state (its time is taken).
    pub fn saved_slice_spans(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<(DateTime<Utc>, DateTime<Utc>)>>;
    pub fn save_group(&mut self, windows: &[NewCandidateWindow]) -> Result<()>;
    /// Slices in state `candidate` overlapping [from, to), with the folder's project filled in.
    pub fn saved_candidates(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<Candidate>>;
    pub fn register_candidate(&mut self, id: &str, input: NewEntry) -> Result<TimeEntry>;
    pub fn discard_candidate(&mut self, id: &str) -> Result<()>;
}
pub struct NewCandidateWindow {
    pub source: String, pub session_id: String,
    pub window_start: DateTime<Utc>, pub window_end: DateTime<Utc>,
    pub folder: Option<String>, pub provisional_title: Option<String>,
    pub slices: Vec<(DateTime<Utc>, DateTime<Utc>)>,
}
```

- 表（`0018_candidates.sql`。列名は既存に合わせてキャメルケース）:
  - `"CandidateWindow"`：`id` PK、`source`、`sessionId`、`windowStart`、`windowEnd`、`folder`（NULL 可）、`provisionalTitle`（NULL 可）、`createdAt`。`(source, sessionId, windowStart)` は一意
  - `"CandidateSlice"`：`id` PK、`windowId`（`CandidateWindow` への外部キー、ON DELETE CASCADE）、`start`、`"end"`、`state`（`'candidate'`・`'registered'`・`'discarded'`、既定 `'candidate'`）、`entryId`（`TimeEntry` への外部キー、ON DELETE SET NULL）。`(start, "end")` に索引
  - `"FolderProject"`：`folder` PK、`projectId`（NULL 可 = プロジェクトなし。`Project` への外部キー、ON DELETE CASCADE）、`updatedAt`

- [ ] **Step 1: 失敗するテストを書く**

```rust
#[test]
fn folders_are_normalised() {
    assert_eq!(normalize_folder("/Users/a/Workspace/app/.claude/worktrees/fix-login-1a2b3c"), "/Users/a/Workspace/app");
    assert_eq!(normalize_folder("/Users/a/Workspace/app/"), "/Users/a/Workspace/app");
    assert_eq!(normalize_folder(r"C:\Users\a\app\.claude\worktrees\x-1"), r"C:\Users\a\app");
    assert_eq!(folder_label("/Users/a/Workspace/app"), "app");
    assert_eq!(folder_label(r"C:\Users\a\app"), "app");
}

#[test] fn migration_adds_the_three_tables()          // 新しい DB を開き、3つの表に SELECT できる
#[test] fn folder_project_round_trips()               // 未設定 → None。Some(p) を入れる → Some(Project(p))。None を入れる → Some(NoProject)
#[test] fn saved_group_comes_back_as_candidates()     // save_group(窓1つ・枠2つ) → saved_candidates が2件、id は Some、provisional_title・folder が入る。saved_windows と saved_slice_spans にも出る
#[test] fn saving_the_same_window_twice_is_refused_quietly() // 同じ (source, sessionId, windowStart) をもう一度 save_group → Ok、枠は増えない
#[test] fn registering_makes_an_entry_and_remembers_the_folder() {
    // seed で作ったプロジェクト p。11/10 10:00-11:00 の候補を NewEntry{project_id: Some(p), title: Some("設計"), start, end, ..} で登録
    // → 返った稼働の start/end/title/project が一致。saved_candidates は空。folder_project(folder) == Some(Project(p))
    // → "AiRegistration" に source・sessionId の行が1つ増え、ai_coverage(source, session) にこの時間が出る
    // → saved_slice_spans にはまだ出る（登録済みでも時間は取られたまま）
}
#[test] fn registering_without_a_project_remembers_no_project() // project_id: None で登録 → Some(NoProject)
#[test] fn registering_over_an_existing_entry_fails_and_keeps_the_candidate() // 同じ時間に稼働を入れてから登録 → Err(code "overlap_requires_confirmation")。saved_candidates にまだある
#[test] fn discarded_candidates_disappear_but_keep_their_time() // discard → saved_candidates に出ない、saved_slice_spans には出る
#[test] fn deleting_the_registered_entry_does_not_bring_the_candidate_back() // 登録 → 稼働を削除 → saved_candidates は空のまま
#[test] fn candidates_are_trimmed_by_later_entries() // 10:00-12:00 の候補があり、10:00-10:30 の稼働を手で入れる → saved_candidates は 10:30-12:00 を返す。全部覆われたら返さない
```

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p track-core candidates_tests`
Expected: FAIL

- [ ] **Step 3: 実装する**

- `normalize_folder`：末尾の区切りを除く。`/.claude/worktrees/<名前>`（`\` の形も）で終わっていたら、その前までにする
- `register_candidate`：枠が `candidate` でなければ `CoreError::code_msg("candidate_gone", "この候補はもうありません。")`。`create_ai_entry` を新しい UUID の `request_id`、枠の `source`・`sessionId`、`allow_overlap: false` で呼ぶ（操作の履歴 `Operation` は作らない。アプリ自身の登録なので、AI の変更の知らせに出さない）。成功したら同じトランザクションで枠を `registered` にし、`entryId` を入れ、窓に `folder` があれば `set_folder_project` する
- `saved_candidates`：その範囲の稼働を引き、覆われた部分を切り取る（`prepare::subtract_coverage` を使う）。1つの枠が2つに分かれたら、最初の1つだけ返す（残りは次に稼働が動いたときに出る）

- [ ] **Step 4: 通ることを確かめる**

Run: `cargo test -p track-core`
Expected: PASS（`db_tests` のマイグレーションの件数を確かめるテストがあれば、18 に直す）

- [ ] **Step 5: コミット**

```bash
git add database/migrations/0018_candidates.sql crates/track-core/src
git commit -m "feat(core): 候補を保存する表と、フォルダとプロジェクトの対応を足す"
```

---

### Task 4: 会話ログを読み、その日の候補を出す

**Files:**
- Create: `crates/track-core/src/candidates/scan.rs`、`crates/track-core/src/candidates/sync.rs`、`crates/track-core/src/candidates/sync_tests.rs`
- Modify: `crates/track-core/src/candidates/mod.rs`、`crates/track-core/src/prepare/mod.rs`（ファイル1つから事実を取り出す処理を共有する）

**Interfaces:**
- Consumes: Task 1 の `DailySession`、Task 2 の `allocate`、Task 3 の `Db` の関数
- Produces:

```rust
/// Reads conversation logs off the DB thread. Keeps what it read per file and re-reads a file
/// only when its size or modified time changed.
#[derive(Default)]
pub struct LogScanner { /* private cache */ }
impl LogScanner {
    /// One walk of the log folders for all `days` (YYYY-MM-DD, JST). Files last modified before the
    /// earliest day are not opened. Automated sessions and subagents are left out.
    pub fn scan(&mut self, env: &PrepareEnv, days: &[String], idle_minutes: i64) -> HashMap<String, Vec<DailySession>>;
}
/// Saves every group that has closed and returns the day's candidates: saved ones (id `Some`)
/// and the still-open ones (id `None`), earliest first. No file I/O.
pub fn sync_day(db: &mut Db, sessions: &[DailySession], day: &str, now: i64, idle_minutes: i64) -> Result<Vec<Candidate>>
```

`sync_day` の手順（署名とテストだけでは決まらない部分）：

1. `saved_windows` にある区間（同じ会話・同じ始まり）を、入力から除く
2. 取られた時間 = その日の稼働 ∪ `saved_slice_spans`。会話ごとに `ai_coverage` も足す。残った区間から `prepare::subtract_coverage` で引く
3. 残りを、始まりの早い順に `allocate` へ渡す
4. 区間が「閉じた」= その区間の最後の時刻から `idle_minutes` 以上たっている。集まりの区間がすべて閉じていたら `save_group`（区間ごとに1つの `NewCandidateWindow`。配分で0分になった区間も、枠なしで保存する）
5. 返すのは `saved_candidates(その日)` と、閉じていない集まりの枠（`id: None`、`project` は `folder_project` で引く）

- [ ] **Step 1: 失敗するテストを書く**

`sync_tests.rs` に、`DailySession` を手で組む小さな道具（`fn session(source, id, cwd, title, times: &[&str], user: &[&str]) -> DailySession`。`windows` は `prepare::daily_windows` で作る）を置く。`now` は文字列で渡す。

```rust
#[test] fn closed_group_is_saved_and_returned()   // 10:00-11:00 の会話、now 12:00 → 候補1件、id は Some、10:00-11:00
#[test] fn open_group_is_returned_without_an_id() // 最後の時刻 11:50、now 12:00 → id None。もう一度呼んでも保存されない
#[test] fn a_group_waits_for_all_its_windows()    // A 10:00-11:00（閉じた）と B 10:30-11:55（開いている）→ どちらも id None
#[test] fn second_sync_changes_nothing()          // 同じ入力で2回 → 同じ id の同じ候補
#[test] fn registered_entries_are_subtracted()    // 10:00-10:30 の稼働がある → 候補は 10:30-11:00
#[test] fn registering_one_keeps_the_others()     // A・B が重なる閉じた集まり。A の候補を登録して再 sync → B の候補の start/end は変わらず、A の候補は出ない
#[test] fn discarding_one_does_not_hand_its_time_over() // B を捨てて再 sync → A の候補は変わらない
#[test] fn late_log_only_gets_what_is_left()      // A 10:00-11:00 を保存したあと、同じ時間帯の C（10:00-11:30、閉じた）が現れる → C の候補は 11:00-11:30 だけ
#[test] fn skill_registrations_are_subtracted()   // record_ai_entry で同じ会話の 10:00-10:30 を登録済み → 候補は 10:30 から
#[test] fn folder_mapping_is_filled_in()          // set_folder_project 済みのフォルダの会話 → project == Some(Project(p))。作業ツリーのフォルダでも同じ
#[test] fn scanner_reads_each_day_and_skips_unchanged_files() {
    // codex・claude の fixture を2日分作る。scan(&env, &[d1, d2], 30) → 日ごとに会話が入る。
    // 自動実行（thread_source: automation）とサブエージェントは入らない。
    // ファイルを1つ消してからもう一度 scan → 消えた会話は出ない。
    // 同じ会話を2つのファイルに分けて置く → 1本として返り、times は両方の和（Review Focus 1）
}
#[test] fn window_crossing_midnight_is_cut_per_day() // 23:30〜00:30 の会話を2日分 scan → 前の日 23:30-24:00、次の日 00:00-00:30。どちらも sync_day で候補になる（Review Focus 5）
#[test] fn session_without_cwd_does_not_break()      // cwd のないログ → folder None、project None で候補になる（Review Focus 4）
```

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p track-core sync_tests`
Expected: FAIL

- [ ] **Step 3: 実装する**

- `prepare/mod.rs` に、1ファイルの行から事実（会話ID、作業フォルダ、題、自動実行か、全部の時刻、発言の時刻）を取り出す関数を置き、`collect_daily_sessions` と `LogScanner` の両方が使う
- `LogScanner` の持ち物は、ファイルのパス →（大きさ、更新時刻、取り出した事実）。日ごとの `DailySession` は、会話ごとに事実を合わせ、その日の時刻だけで `daily_windows` を作る
- `DailySession.messages` は、`LogScanner` では空のままでよい（名前付けは次の計画）

- [ ] **Step 4: 通ることを確かめる**

Run: `cargo test -p track-core`
Expected: PASS

- [ ] **Step 5: コミット**

```bash
git add crates/track-core/src
git commit -m "feat(core): 会話ログを読み、閉じた集まりの配分を保存して候補を返す"
```

---

### Task 5: アプリが定期的に会話ログを読む

**Files:**
- Create: `crates/track-app/src/candidates.rs`、`crates/track-app/src/candidates_tests.rs`
- Modify: `crates/track-app/src/data/mod.rs`、`crates/track-app/src/app.rs`、`crates/track-app/src/main.rs`（モジュールの宣言）、`crates/track-core/src/config.rs`、`crates/track-core/src/model.rs`（`AppConfig`）、`crates/track-app/src/settings/ai.rs`、`crates/track-app/src/calendar/mod.rs`（出ている期間を `AppState` に伝える）

**Interfaces:**
- Consumes: Task 4 の `LogScanner`・`sync_day`、Task 3 の `register_candidate`・`discard_candidate`
- Produces:
  - `Config`・`ConfigPatch`・`AppConfig` に `candidates_enabled: bool`（`gpui-config.json` のキーは `candidatesEnabled`、既定 `true`）
  - `DataClient::sync_candidates(&self, days: Vec<(String, Vec<DailySession>)>, now: i64) -> impl Future<Output = DataResult<Vec<Candidate>>>`（日ごとに `sync_day` を呼んでつなげる。op 名 `"sync_candidates"`）
  - `DataClient::register_candidate(&self, id: String, body: NewEntry) -> impl Future<Output = DataResult<TimeEntry>>`（op 名 `"register_candidate"`）
  - `DataClient::discard_candidate(&self, id: String) -> impl Future<Output = DataResult<()>>`（op 名 `"discard_candidate"`）
  - `AppState` に `pub candidates: Vec<Candidate>`、`pub candidate_range: Option<(NaiveDate, NaiveDate)>`（カレンダーに出ている期間。終わりは含まない）、`pub fn refresh_candidates(&mut self, cx: &mut Context<Self>)`
  - `StateEvent::CandidatesChanged`
  - `pub fn scan_days(range: Option<(NaiveDate, NaiveDate)>, today: NaiveDate) -> Vec<NaiveDate>`（`candidates.rs`。出ている日 ∪ 今日とその前の3日、重複なし、昇順）
  - `pub const SCAN_EVERY: Duration`（5分）

- [ ] **Step 1: 失敗するテストを書く**

```rust
#[test]
fn scan_days_are_the_visible_days_plus_today_and_three_before() {
    let d = |m, day| NaiveDate::from_ymd_opt(2026, m, day).unwrap();
    assert_eq!(scan_days(None, d(12, 2)), vec![d(11, 29), d(11, 30), d(12, 1), d(12, 2)]);
    assert_eq!(scan_days(Some((d(12, 1), d(12, 3))), d(12, 2)), vec![d(11, 29), d(11, 30), d(12, 1), d(12, 2)]);
    assert_eq!(scan_days(Some((d(11, 16), d(11, 18))), d(12, 2)), vec![d(11, 16), d(11, 17), d(11, 29), d(11, 30), d(12, 1), d(12, 2)]);
}

#[gpui::test]
fn candidates_reach_the_state_after_a_refresh(cx: &mut TestAppContext) {
    // 一時フォルダに claude のログを置き、TRACK_CLAUDE_PROJECTS_DIR と CODEX_SESSIONS_DIR をそこに向ける
    // （PrepareEnv を差し替えられるように、AppState に `pub scan_env: Option<PrepareEnv>` のテスト用の口を置く）。
    // open_app_db → state.refresh_candidates → wait_io → state.candidates.len() == 1、StateEvent::CandidatesChanged が1回出る
}

#[gpui::test]
fn nothing_is_read_while_the_setting_is_off(cx: &mut TestAppContext) // candidates_enabled: false → refresh しても candidates は空
```

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p track-app candidates`
Expected: FAIL

- [ ] **Step 3: 実装する**

- `refresh_candidates`：`candidates_enabled` が切なら `candidates` を空にして終える。入なら、`LogScanner::scan` を `cx.background_spawn` で走らせ（`LogScanner` は `Arc<Mutex<_>>` で `AppState` が持つ）、終わったら `sync_candidates` を呼び、結果を `candidates` に入れて `CandidatesChanged` を出す。走っている最中の呼び出しは、終わったあとにもう1回だけ走らせる
- 呼ぶ場面：起動して参照データを読み終えたとき、`SCAN_EVERY` ごと（`watch_external_changes` と同じ形のタスク）、ウインドウが前に出たとき、`candidate_range` が変わったとき、`refresh_all` のあと（外からの変更で稼働が増えたら候補が減るため）
- 設定の画面（`settings/ai.rs`）に「会話からの候補」の見出しと、チェックボックス「AI との会話から候補を出す」を置く。保存は、このページの今の保存の流れに乗せる。`debug_selector` は `candidates-enabled`
- 開発用ガードで DB が開けないとき（`DataError`）は、何も出さずに終える

- [ ] **Step 4: 通ることを確かめる**

Run: `cargo test -p track-app && cargo test -p track-core`
Expected: PASS

- [ ] **Step 5: コミット**

```bash
git add crates
git commit -m "feat(app): 会話ログを5分ごとに読み、候補を持つ"
```

---

### Task 6: 候補をカレンダーに薄い枠で出す

**Files:**
- Create: `crates/track-app/src/calendar/candidate_block.rs`
- Modify: `crates/track-app/src/calendar/mod.rs`（`render_column`）、`crates/track-app/src/ui/theme.rs`、`crates/track-app/src/calendar_tests.rs`

**Interfaces:**
- Consumes: `AppState.candidates`、`StateEvent::CandidatesChanged`、`repo::candidates::folder_label`
- Produces:
  - `Palette` に `candidate_border`・`candidate_bg`・`candidate_text`（明・暗の両方）
  - `pub fn candidate_label(c: &Candidate) -> String`：`"Claude Code · <フォルダ名>"`／`"Codex · <フォルダ名>"`。フォルダがなければツール名だけ
  - `pub fn render_candidate(p: Palette, c: &Candidate, index: usize, look: BlockLook) -> Stateful<Div>`
  - `debug_selector`：枠は `candidate-<日の中の番号>`、作業中の印は `candidate-open-<番号>`

見た目の決め：

- 枠は破線（`border_dashed`）の `candidate_border`、地は `candidate_bg`。1行目に `candidate_label`、2行目に `provisional_title`（なければ出さない）。右に所要時間（稼働の枠と同じ `duration` の書き方）
- `id` が `None` の候補は、ラベルの右に「作業中」と出し、押しても何も起きない（カーソルは既定のまま）
- 稼働と同じ列の割り付け（`layout_blocks`）に入れる。稼働と候補が同じ時間にあれば、横に並ぶ
- 候補は、選択・移動・端の引きのばし・矢印キーの移動・`⌘A` の対象にしない。フッターの合計にも入れない

- [ ] **Step 1: 失敗するテストを書く**

```rust
#[gpui::test]
fn candidates_are_drawn_in_their_day_column(cx: &mut TestAppContext) {
    // state.candidates に、visible_weekday() の 10:00-11:00（id Some、Claude、folder "/w/app"、題 "仮の題"）と
    // 13:00-13:30（id None）を入れて CandidatesChanged を出す。
    // "candidate-0" の位置：上端が同じ日の 10:00 の稼働の枠と同じ y、高さは1時間ぶん。列の中に収まる。
    // "candidate-0" の文に "Claude Code · app" と "仮の題" が出る。
    // "candidate-open-1" がある。"candidate-open-0" はない。
}

#[gpui::test]
fn a_candidate_beside_an_entry_shares_the_column(cx: &mut TestAppContext) // 同じ 10:00-11:00 に稼働と候補 → 2つの枠が重ならず、幅はおよそ半分ずつ

#[gpui::test]
fn candidates_do_not_count_in_the_footer_total(cx: &mut TestAppContext)  // 稼働1時間＋候補1時間の日 → フッターの合計は1時間のまま

#[test]
fn candidate_labels_name_the_tool_and_folder() {
    // source "claude"・folder Some("/Users/a/app") → "Claude Code · app"
    // source "codex"・folder Some(r"C:\Users\a\app") → "Codex · app"
    // folder None → "Claude Code"
}
```

色を生で書いていないことは、既存のテストがこのファイルも見る形になっているかを確かめ、見ていなければ対象に足す。

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p track-app candidate`
Expected: FAIL

- [ ] **Step 3: 実装する**

- `render_column`：その日の候補を `entries_for_day` と同じ考え方で切り出し、稼働の `spans` に続けて候補の時間を足してから `layout_blocks` に渡す。候補は稼働より先に描く（稼働が上に来る）
- `CalendarView::new` で `StateEvent::CandidatesChanged` を受けたら `cx.notify()`
- `ensure_loaded` で出ている期間が変わったら、`AppState.candidate_range` を更新して `refresh_candidates` を呼ぶ

- [ ] **Step 4: 通ることを確かめる**

Run: `cargo test -p track-app`
Expected: PASS

- [ ] **Step 5: コミット**

```bash
git add crates/track-app
git commit -m "feat(calendar): 会話からの候補を薄い枠で出す"
```

---

### Task 7: 候補を押して、直して登録する・捨てる

**Files:**
- Modify: `crates/track-app/src/calendar/edit_dialog.rs`、`crates/track-app/src/calendar/mod.rs`、`crates/track-app/src/calendar/candidate_block.rs`、`crates/track-app/src/calendar_tests.rs`

**Interfaces:**
- Consumes: `DataClient::register_candidate`・`discard_candidate`、`AppState::refresh_candidates`、`Candidate`
- Produces:
  - `EditForm::for_candidate(c: &Candidate, projects: Vec<Project>, tags: Vec<Tag>, window: &mut Window, cx: &mut Context<Self>) -> Self`
  - `EditEvent::Register(String, NewEntry)`、`EditEvent::Discard(String)`（どちらも先頭は候補の id）
  - `CalendarView::open_candidate(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>)`
  - `debug_selector`：`candidate-register`、`candidate-discard`、`candidate-error`

動きの決め：

- 候補（`id` が `Some`）を押すと、稼働の編集と同じダイアログが「候補を登録」という題で開く
- 入っている値：時間は候補の時間、タイトルは `provisional_title`（なければ空）、プロジェクトは `project` が `Some(Project(id))` ならそれ、ほかは「プロジェクトなし」、メモは空、休憩は 0
- ボタンは「登録」と「捨てる」。「保存」「削除」は出さない。タイトルが空のあいだ、「登録」は押せない
- 「登録」：`register_candidate` を呼ぶ。成功したらダイアログを閉じ、カレンダーを `reload`、`refresh_candidates` を呼ぶ。知らせは出さない（成功は何も出さない、の決まり）
- 失敗したら、ダイアログを閉じずに、その中に赤字で理由を出す（`candidate-error`）。`overlap_requires_confirmation` のときの文は「この時間には、すでに稼働があります。時間を直してください。」（Review Focus 3）
- 「捨てる」：確認なしで `discard_candidate` を呼び、閉じて `refresh_candidates`。ステータスバーに、削除と同じ形の知らせ「候補を捨てました：<ラベル>」を出す（元に戻すは付けない）
- 時間は15分単位でしか登録できない。編集のダイアログが15分単位でない時刻を受け付ける作りなら、登録の前に確かめて同じ場所に理由を出す

- [ ] **Step 1: 失敗するテストを書く**

```rust
#[gpui::test]
fn registering_a_candidate_turns_it_into_an_entry(cx: &mut TestAppContext) {
    // DB に閉じた集まりの候補を1つ保存しておく（Fixture::db() で save_group）。フォルダの対応は Alpha。
    // refresh_candidates → "candidate-0" を押す → ダイアログの題が「候補を登録」、タイトルは仮の題、プロジェクトは Alpha。
    // タイトルを「設計の見直し」に直して "candidate-register" を押す → wait_io。
    // → その時間に、題「設計の見直し」・プロジェクト Alpha の稼働の枠がある。"candidate-0" はない。
    // → DB の CandidateSlice は registered。
}

#[gpui::test]
fn register_is_disabled_without_a_title(cx: &mut TestAppContext)        // 仮の題のない候補を開く → "candidate-register" は押せない。題を入れると押せる

#[gpui::test]
fn overlap_error_stays_in_the_dialog(cx: &mut TestAppContext)           // 候補を開いたあとで同じ時間の稼働を DB に入れる → 登録 → "candidate-error" に「この時間には、すでに稼働があります。」、ダイアログは開いたまま

#[gpui::test]
fn discarding_removes_the_candidate_for_good(cx: &mut TestAppContext)   // "candidate-discard" → 枠が消える。refresh_candidates をもう一度呼んでも戻らない

#[gpui::test]
fn open_candidates_do_not_open_the_dialog(cx: &mut TestAppContext)      // id None の候補を押す → ダイアログは開かない

#[gpui::test]
fn the_edited_time_is_what_gets_registered(cx: &mut TestAppContext)     // 10:00-11:00 の候補を開き、終わりを 10:30 に直して登録 → 稼働は 10:00-10:30。再 refresh しても 10:30-11:00 の候補は戻らない
```

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p track-app candidate`
Expected: FAIL

- [ ] **Step 3: 実装する**

`EditForm` に候補用の入口と2つのイベントを足し、`open_edit` と同じ形で `open_candidate` を書く。登録の結果を待つあいだもダイアログを持っていられるように、`edit_sub` の中では閉じず、結果を受けてから閉じる。

- [ ] **Step 4: 通ることを確かめる**

Run: `cargo test --workspace && cargo clippy --workspace --all-targets && cargo clippy --workspace --all-targets --features track-core/real-data`
Expected: テストは PASS、clippy は警告ゼロ

- [ ] **Step 5: コミット**

```bash
git add crates/track-app
git commit -m "feat(calendar): 候補を押して、直して登録する・捨てる"
```

---

### Task 8: 実画面で確かめ、説明を直す

**Files:**
- Modify: `README.md`、`docs/DEVELOPMENT.md`、`CLAUDE.md`（「コード配置」に `candidates/` を足す）

- [ ] **Step 1: アプリを作り直して起動する**

```bash
scripts/prepare-db.sh --force
cargo build --workspace
TRACK_DATA_DIR="$HOME/.track-gpui" cargo run
```

- [ ] **Step 2: 直近の勤務日を開いて確かめる**

- 2026-11-30 と 2026-12-01 を開く。その日の「登録済みの稼働の合計 ＋ 候補の合計」が、issue #14 の表の「重なりを除いた合計」（11/30 は 6:45、12/1 は 8:15）を超えない。差があるときは、登録済みの稼働が会話のない時間を含んでいるかを見て説明できること
- 毎朝 8:00 の会話と、平日 18:15 前後の Codex の会話が候補に出ていない
- 今動いている会話が「作業中」と出て、押しても開かない
- 候補を1つ登録し、もう1つ捨てる。アプリを開き直しても、登録したものは稼働のまま、捨てたものは出ない
- 同じフォルダの別の候補を開くと、さっき登録したプロジェクトが入っている
- 設定の「AI との会話から候補を出す」を切ると、候補が消える。入れると戻る
- `scripts/winshot.sh` で、明るい表示と暗い表示のカレンダーを撮って見比べる

- [ ] **Step 3: 本物のデータに触れていないことを確かめる**

Run: `ls -l ~/.track/track.db`
Expected: 更新時刻が、この作業を始める前のまま

- [ ] **Step 4: 説明を直す**

- `README.md`：「AI との会話から候補を出す」の使い方を数行。読む場所（`~/.claude/projects`・`~/.codex/sessions`）、登録と捨てる、設定で切れること
- `docs/DEVELOPMENT.md`・`CLAUDE.md`：`track-core/src/candidates/` の役割

- [ ] **Step 5: コミット**

```bash
git add README.md docs/DEVELOPMENT.md CLAUDE.md
git commit -m "docs: 会話からの候補の使い方と置き場所を書く"
```

---

## この計画に含めないもの（次の計画）

- 名前付け（タイトルとメモ、指示の欄、名前付けに使う AI、秘密の値の検査、まとめて登録）
- 自動で登録する設定、知らせと元に戻す
- 2 を使ってみて分かったこと（枠の見え方、15分の細切れ、配分の違和感）は、次の計画の前に設計書へ戻す
