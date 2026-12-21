-- 仅在新建空库执行。每次连接重新开启外键。
PRAGMA foreign_keys=ON;
PRAGMA journal_mode=WAL;
PRAGMA synchronous=FULL;
BEGIN IMMEDIATE;
-- 独立记录根
CREATE TABLE "privacy_root" (
  instance_id TEXT,
  singleton INTEGER NOT NULL CHECK(singleton>0),
  lineage TEXT NOT NULL,
  PRIMARY KEY(instance_id),
  CHECK(singleton=1),
  UNIQUE(singleton)
) STRICT;
-- 隐私恢复依据
CREATE TABLE "privacy_epoch" (
  instance_id TEXT,
  epoch INTEGER CHECK(epoch>0),
  lineage TEXT NOT NULL,
  digest TEXT NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('recorded')),
  created_at INTEGER NOT NULL,
  PRIMARY KEY(instance_id,epoch),
  FOREIGN KEY(instance_id) REFERENCES "privacy_root"(instance_id)
) STRICT;
-- 独立隐私记录
CREATE TABLE "privacy_log" (
  instance_id TEXT,
  epoch INTEGER CHECK(epoch>0),
  item_id TEXT,
  scope TEXT NOT NULL,
  target_kind TEXT NOT NULL CHECK(target_kind IN ('memory','source')),
  target_ref TEXT NOT NULL,
  source_range TEXT,
  match_ref TEXT,
  source_seq INTEGER NOT NULL CHECK(source_seq>=0),
  receipt_id TEXT NOT NULL,
  actor_id TEXT NOT NULL,
  requested_at INTEGER NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('deny')),
  PRIMARY KEY(instance_id,epoch,item_id),
  FOREIGN KEY(instance_id,epoch) REFERENCES "privacy_epoch"(instance_id,epoch)
) STRICT;
CREATE TRIGGER ck_privacy_root_1 BEFORE UPDATE ON "privacy_root"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_privacy_root_2 BEFORE DELETE ON "privacy_root"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_privacy_epoch_1 BEFORE INSERT ON "privacy_epoch"
WHEN NEW.epoch<>(SELECT coalesce(max(epoch),0)+1 FROM privacy_epoch WHERE instance_id=NEW.instance_id) OR NEW.lineage IS NOT (SELECT lineage FROM privacy_root WHERE instance_id=NEW.instance_id)
BEGIN SELECT RAISE(ABORT,'隐私记录断档或世代不符'); END;
CREATE TRIGGER ck_privacy_epoch_2 BEFORE UPDATE ON "privacy_epoch"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_privacy_epoch_3 BEFORE DELETE ON "privacy_epoch"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_privacy_log_1 BEFORE UPDATE ON "privacy_log"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER ck_privacy_log_2 BEFORE DELETE ON "privacy_log"
WHEN 1
BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
PRAGMA user_version=1;
COMMIT;
