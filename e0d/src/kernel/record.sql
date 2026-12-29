-- 记录只允许追加。哈希链由宿主内核写入。
CREATE TABLE IF NOT EXISTS model_egress(
    id INTEGER PRIMARY KEY CHECK(id=1),
    warning TEXT NOT NULL DEFAULT '',
    desktop INTEGER NOT NULL DEFAULT 0,
    phone INTEGER NOT NULL DEFAULT 0
);
INSERT OR IGNORE INTO model_egress(id) VALUES(1);
CREATE TABLE IF NOT EXISTS events(
 seq INTEGER PRIMARY KEY AUTOINCREMENT,id TEXT NOT NULL UNIQUE,at INTEGER NOT NULL,kind TEXT NOT NULL,
 goal_id TEXT NOT NULL,flow_id TEXT NOT NULL,task_id TEXT NOT NULL,group_id TEXT NOT NULL,member_id TEXT NOT NULL,
 action_id TEXT NOT NULL,attempt_id TEXT NOT NULL,cause TEXT NOT NULL,build TEXT NOT NULL,data TEXT NOT NULL,
 corrects TEXT NOT NULL,post_id TEXT NOT NULL,read_of TEXT NOT NULL,prev_hash TEXT NOT NULL,hash TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS event_task ON events(task_id,seq);
CREATE INDEX IF NOT EXISTS event_group ON events(group_id,seq);
CREATE INDEX IF NOT EXISTS event_action ON events(action_id,seq) WHERE action_id<>'';
CREATE INDEX IF NOT EXISTS event_attempt ON events(attempt_id,seq);
CREATE TRIGGER IF NOT EXISTS immutable_event BEFORE UPDATE ON events BEGIN SELECT RAISE(ABORT,'记录只允许追加'); END;
CREATE TRIGGER IF NOT EXISTS permanent_event BEFORE DELETE ON events BEGIN SELECT RAISE(ABORT,'记录只允许追加'); END;
