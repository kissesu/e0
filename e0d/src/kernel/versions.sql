
-- 一个可执行构建可加载多组能力，重复采用同一内容沿用版本号。
CREATE TABLE IF NOT EXISTS releases(
 id TEXT PRIMARY KEY, fingerprint TEXT NOT NULL UNIQUE, manifest TEXT NOT NULL, abilities TEXT NOT NULL,
 created_at INTEGER NOT NULL
);
-- 即使恢复到同一组能力，这次选择和当时的全部依据仍单独留存。
CREATE TABLE IF NOT EXISTS release_choices(
 seq INTEGER PRIMARY KEY, event_id TEXT NOT NULL UNIQUE, release_id TEXT NOT NULL REFERENCES releases(id),
 cause TEXT NOT NULL, reason TEXT NOT NULL, task_id TEXT NOT NULL, member_id TEXT NOT NULL,
 config TEXT NOT NULL, at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS release_history ON release_choices(release_id,seq);
CREATE TABLE IF NOT EXISTS release_loads(
 event_id TEXT PRIMARY KEY, operation TEXT NOT NULL, instance TEXT NOT NULL,
 phase TEXT NOT NULL, release_id TEXT NOT NULL, evidence TEXT NOT NULL, at INTEGER NOT NULL,
 UNIQUE(operation,instance,phase)
);
CREATE TABLE IF NOT EXISTS task_releases(
 task_id TEXT PRIMARY KEY REFERENCES tasks(id), release_id TEXT NOT NULL REFERENCES releases(id),
 choice INTEGER NOT NULL REFERENCES release_choices(seq), snapshot TEXT NOT NULL, at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS released_tasks ON task_releases(release_id,at);
CREATE TRIGGER IF NOT EXISTS immutable_release BEFORE UPDATE ON releases BEGIN SELECT RAISE(ABORT,'版本只允许追加'); END;
CREATE TRIGGER IF NOT EXISTS permanent_release BEFORE DELETE ON releases BEGIN SELECT RAISE(ABORT,'版本只允许追加'); END;
CREATE TRIGGER IF NOT EXISTS immutable_choice BEFORE UPDATE ON release_choices BEGIN SELECT RAISE(ABORT,'选择只允许追加'); END;
CREATE TRIGGER IF NOT EXISTS permanent_choice BEFORE DELETE ON release_choices BEGIN SELECT RAISE(ABORT,'选择只允许追加'); END;
CREATE TRIGGER IF NOT EXISTS immutable_load BEFORE UPDATE ON release_loads BEGIN SELECT RAISE(ABORT,'运行记录只允许追加'); END;
CREATE TRIGGER IF NOT EXISTS permanent_load BEFORE DELETE ON release_loads BEGIN SELECT RAISE(ABORT,'运行记录只允许追加'); END;
CREATE TRIGGER IF NOT EXISTS immutable_binding BEFORE UPDATE ON task_releases BEGIN SELECT RAISE(ABORT,'任务已绑定版本'); END;
CREATE TRIGGER IF NOT EXISTS permanent_binding BEFORE DELETE ON task_releases BEGIN SELECT RAISE(ABORT,'任务已绑定版本'); END;
