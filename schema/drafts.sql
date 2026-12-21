-- 仅在新建空库执行。每次连接重新开启外键。
PRAGMA foreign_keys=ON;
PRAGMA journal_mode=WAL;
PRAGMA synchronous=FULL;
BEGIN IMMEDIATE;
-- 本机草稿
CREATE TABLE "draft" (
  owner_id TEXT,
  project_id TEXT,
  mode TEXT,
  target_id TEXT,
  text TEXT NOT NULL,
  media_order TEXT NOT NULL,
  revision INTEGER NOT NULL CHECK(revision>0),
  updated_at INTEGER NOT NULL,
  PRIMARY KEY(owner_id,project_id,mode,target_id)
) STRICT;
CREATE TRIGGER ck_draft_1 BEFORE UPDATE ON "draft"
WHEN NEW.revision<>OLD.revision+1
BEGIN SELECT RAISE(ABORT,'草稿修订冲突'); END;
CREATE TRIGGER ck_draft_2 BEFORE UPDATE ON "draft"
WHEN (NEW.owner_id,NEW.project_id,NEW.mode,NEW.target_id) IS NOT (OLD.owner_id,OLD.project_id,OLD.mode,OLD.target_id)
BEGIN SELECT RAISE(ABORT,'不可改换草稿目标'); END;
PRAGMA user_version=1;
COMMIT;
