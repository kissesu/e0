-- 按本次修复保留独立证据。同一类问题可以在以后再次立项。
CREATE TABLE IF NOT EXISTS improvement_runs(
 id TEXT PRIMARY KEY, issue TEXT NOT NULL REFERENCES problems(id), stage TEXT NOT NULL,
 source_rev INTEGER NOT NULL, evaluation_rev INTEGER NOT NULL, goal_rev INTEGER NOT NULL,
 initial_manifest TEXT NOT NULL, initial_commit TEXT NOT NULL DEFAULT '',
 fix_group TEXT NOT NULL, fix_task TEXT NOT NULL, check_group TEXT NOT NULL DEFAULT '', check_task TEXT NOT NULL DEFAULT '',
 commit_id TEXT NOT NULL DEFAULT '', candidate TEXT NOT NULL DEFAULT '{}', proposal TEXT NOT NULL DEFAULT '',
 first_signal TEXT NOT NULL, signal_count INTEGER NOT NULL, since INTEGER NOT NULL DEFAULT 0,
 adopted_cursor INTEGER NOT NULL DEFAULT 0, restoration TEXT NOT NULL DEFAULT '{}', cleaned INTEGER NOT NULL DEFAULT 0,
 baseline TEXT NOT NULL DEFAULT '{}', comparison TEXT NOT NULL DEFAULT '{}',
 reason TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS improvement_stage ON improvement_runs(stage,updated_at);
CREATE TABLE IF NOT EXISTS improvement_checks(
 receipt TEXT PRIMARY KEY REFERENCES events(id), run TEXT NOT NULL REFERENCES improvement_runs(id),
 kind TEXT NOT NULL, revision TEXT NOT NULL, round INTEGER NOT NULL,
 status INTEGER NOT NULL, passed INTEGER NOT NULL, result_hash TEXT NOT NULL, at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS improvement_result ON improvement_checks(run,kind,revision);
CREATE TRIGGER IF NOT EXISTS immutable_rerun BEFORE UPDATE ON improvement_checks
    BEGIN SELECT RAISE(ABORT,'复跑回执只允许追加'); END;
CREATE TRIGGER IF NOT EXISTS permanent_rerun BEFORE DELETE ON improvement_checks
    BEGIN SELECT RAISE(ABORT,'复跑回执不可删除'); END;
