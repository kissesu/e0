-- 原码和私钥不进入业务库、请求去重表及记录流。
CREATE TABLE IF NOT EXISTS approval_key(
 id INTEGER PRIMARY KEY CHECK(id=1),generation INTEGER NOT NULL DEFAULT 0,
 public_key TEXT NOT NULL DEFAULT '',recovery_hash TEXT NOT NULL DEFAULT '',
 failures INTEGER NOT NULL DEFAULT 0,retry_at INTEGER NOT NULL DEFAULT 0
);
INSERT OR IGNORE INTO approval_key(id) VALUES(1);
CREATE TABLE IF NOT EXISTS key_challenges(
 id TEXT PRIMARY KEY,action TEXT NOT NULL,new_key TEXT NOT NULL,nonce TEXT NOT NULL UNIQUE,
 generation INTEGER NOT NULL,expires INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS proposals(
 id TEXT PRIMARY KEY,kind TEXT NOT NULL,author TEXT NOT NULL,reason TEXT NOT NULL,
 change TEXT NOT NULL,digest TEXT NOT NULL,nonce TEXT NOT NULL UNIQUE,generation INTEGER NOT NULL,
 state TEXT NOT NULL DEFAULT 'pending',created_at INTEGER NOT NULL,resolved_at INTEGER
);
CREATE INDEX IF NOT EXISTS awaiting_signature ON proposals(state,created_at);
CREATE TABLE IF NOT EXISTS approval_policy(
 kind TEXT PRIMARY KEY,rev INTEGER NOT NULL,body TEXT NOT NULL
);
INSERT OR IGNORE INTO approval_policy VALUES
 ('monitor',1,'{"record_checks":true,"details":true}'),
 ('evaluation',1,'{"cases":["original","normal","history"],"repetitions":1}'),
 ('source',1,'{"directory":""}');
CREATE TABLE IF NOT EXISTS release_permits(
 digest TEXT PRIMARY KEY,previous TEXT NOT NULL,proposal TEXT NOT NULL,generation INTEGER NOT NULL
);
