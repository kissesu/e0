CREATE TABLE IF NOT EXISTS problem_signals(
 id TEXT PRIMARY KEY, code TEXT NOT NULL, receipt TEXT NOT NULL, metric INTEGER NOT NULL,
 reproduce TEXT NOT NULL, cluster TEXT NOT NULL, created_at INTEGER NOT NULL,
 UNIQUE(receipt,code)
);
CREATE INDEX IF NOT EXISTS problem_cluster ON problem_signals(cluster,created_at);
-- 新旧修复都在立项时记录信号，重开只统计最后一次立项后的新证据。
CREATE INDEX IF NOT EXISTS problem_assigned ON events(json_extract(data,'$.issue')) WHERE kind='improvement.assigned';
CREATE TABLE IF NOT EXISTS problems(
 id TEXT PRIMARY KEY, cluster TEXT NOT NULL UNIQUE, code TEXT NOT NULL, reproduce TEXT NOT NULL,
 first_signal TEXT NOT NULL REFERENCES problem_signals(id), last_signal TEXT NOT NULL REFERENCES problem_signals(id),
 frequency INTEGER NOT NULL, priority INTEGER NOT NULL, state TEXT NOT NULL, goal_id TEXT NOT NULL DEFAULT '',
 created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
);

-- 单次具名失败等待低优先级复跑。只存信号和授权版号，执行参数来自宿主检查原件。
CREATE TABLE IF NOT EXISTS problem_replays(
 signal TEXT PRIMARY KEY REFERENCES problem_signals(id),source_rev INTEGER NOT NULL,spec TEXT NOT NULL,receipt TEXT NOT NULL DEFAULT ''
);
