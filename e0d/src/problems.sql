CREATE TABLE IF NOT EXISTS problem_signals(
 id TEXT PRIMARY KEY, code TEXT NOT NULL, receipt TEXT NOT NULL, metric INTEGER NOT NULL,
 reproduce TEXT NOT NULL, cluster TEXT NOT NULL, created_at INTEGER NOT NULL,
 UNIQUE(receipt,code)
);
CREATE INDEX IF NOT EXISTS problem_cluster ON problem_signals(cluster,created_at);
CREATE TABLE IF NOT EXISTS problems(
 id TEXT PRIMARY KEY, cluster TEXT NOT NULL UNIQUE, code TEXT NOT NULL, reproduce TEXT NOT NULL,
 first_signal TEXT NOT NULL REFERENCES problem_signals(id), last_signal TEXT NOT NULL REFERENCES problem_signals(id),
 frequency INTEGER NOT NULL, priority INTEGER NOT NULL, state TEXT NOT NULL, goal_id TEXT NOT NULL DEFAULT '',
 created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
);
