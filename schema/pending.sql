-- 窗口收到业务结果并处理草稿前保留请求号。仅存摘要和表单选项，不存正文或确认票。
CREATE TABLE IF NOT EXISTS pending_submission(
 instance_id TEXT REFERENCES root(instance_id),
 scope TEXT,
 actor_id TEXT REFERENCES actor(actor_id),
 target TEXT,
 args_digest TEXT,
 request_id TEXT NOT NULL UNIQUE,
 draft_digest TEXT,
 options TEXT,
 last_used INTEGER NOT NULL,
 PRIMARY KEY(instance_id,scope,actor_id,target,args_digest)
) STRICT;
