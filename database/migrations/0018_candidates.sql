-- Candidates: unregistered time found in AI conversation logs.
-- A window is one conversation's unbroken stretch; once the group of overlapping windows it
-- belongs to has closed, its share of the time is saved here as slices and never recomputed.
CREATE TABLE "CandidateWindow" (
  "id" TEXT NOT NULL PRIMARY KEY,
  "source" TEXT NOT NULL,
  "sessionId" TEXT NOT NULL,
  "windowStart" DATETIME NOT NULL,
  "windowEnd" DATETIME NOT NULL,
  "folder" TEXT,
  "provisionalTitle" TEXT,
  "createdAt" DATETIME NOT NULL
);
CREATE UNIQUE INDEX "CandidateWindow_source_sessionId_windowStart_key" ON "CandidateWindow" ("source", "sessionId", "windowStart");

-- state: 'candidate' (shown), 'registered' (became entryId) or 'discarded'. Whatever the state,
-- the slice keeps its time: it is not handed to another conversation.
CREATE TABLE "CandidateSlice" (
  "id" TEXT NOT NULL PRIMARY KEY,
  "windowId" TEXT NOT NULL,
  "start" DATETIME NOT NULL,
  "end" DATETIME NOT NULL,
  "state" TEXT NOT NULL DEFAULT 'candidate',
  "entryId" TEXT,
  FOREIGN KEY ("windowId") REFERENCES "CandidateWindow" ("id") ON DELETE CASCADE ON UPDATE CASCADE,
  FOREIGN KEY ("entryId") REFERENCES "TimeEntry" ("id") ON DELETE SET NULL ON UPDATE CASCADE
);
CREATE INDEX "CandidateSlice_start_end_idx" ON "CandidateSlice" ("start", "end");

-- The project last registered from a work folder. A NULL projectId means "no project" was chosen.
CREATE TABLE "FolderProject" (
  "folder" TEXT NOT NULL PRIMARY KEY,
  "projectId" TEXT,
  "updatedAt" DATETIME NOT NULL,
  FOREIGN KEY ("projectId") REFERENCES "Project" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);
