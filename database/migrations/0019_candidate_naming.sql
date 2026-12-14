-- Candidate naming: the user's own wording guides for the AI-written title and memo.
ALTER TABLE "Settings" ADD COLUMN "candidateTitleGuide" TEXT NOT NULL DEFAULT '';
ALTER TABLE "Settings" ADD COLUMN "candidateMemoGuide" TEXT NOT NULL DEFAULT '';
UPDATE "Settings" SET
  "candidateTitleGuide" = '社外の人が読んで分かる言葉で書く。社内の略語や作業中の呼び名は使わない。「〇〇の実装」「〇〇の調査」のように、何をしたかで終える。30文字以内。',
  "candidateMemoGuide" = 'あとで自分が思い出せるように、やったことと決めたことを箇条書きで2〜4行。1行は40文字まで。課題番号やファイル名は残す。';

-- The AI-written name of a displayed candidate. The key is the candidate's slice ids, sorted and
-- joined by ',' (a merged candidate is keyed by the whole set, so a changed merge starts afresh).
-- A NULL title means the request failed so far; failures counts the failed requests.
CREATE TABLE "CandidateName" (
  "key" TEXT NOT NULL PRIMARY KEY,
  "title" TEXT,
  "memo" TEXT,
  "guessedProjectId" TEXT,
  "flagged" INTEGER NOT NULL DEFAULT 0,
  "failures" INTEGER NOT NULL DEFAULT 0,
  "updatedAt" DATETIME NOT NULL,
  FOREIGN KEY ("guessedProjectId") REFERENCES "Project" ("id") ON DELETE SET NULL ON UPDATE CASCADE
);
