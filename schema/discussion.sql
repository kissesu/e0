-- 项目讨论。对话和附件清单保存在这里，过程写入统一的会话事件，新用量写入 model_meter。
-- project 不设外键：旧记录可能属于已不在库中的项目，仍须原样保留并计入总用量。
CREATE TABLE discussion(
 id TEXT PRIMARY KEY, project TEXT NOT NULL,
 provider TEXT NOT NULL CHECK(provider IN ('claude','codex')), model TEXT NOT NULL,
 place TEXT, created INTEGER NOT NULL, archived INTEGER, origin TEXT UNIQUE
) STRICT;
CREATE UNIQUE INDEX discussion_current ON discussion(project) WHERE archived IS NULL;
-- 供应商会话。spent 是该会话已上报的累计费用，用来拆出单轮，未知时为空。
CREATE TABLE discussion_thread(
 discussion TEXT NOT NULL REFERENCES discussion(id), provider TEXT NOT NULL,
 thread TEXT NOT NULL, spent INTEGER, PRIMARY KEY(discussion,provider)
) STRICT;
-- 导入的旧消息序号不大于零，始终排在新消息之前。detail 保存正文以外的全部字段。
CREATE TABLE discussion_message(
 discussion TEXT NOT NULL REFERENCES discussion(id), seq INTEGER NOT NULL,
 message_id TEXT NOT NULL, text TEXT NOT NULL, detail TEXT NOT NULL CHECK(json_valid(detail)),
 turn_id TEXT UNIQUE REFERENCES turn(turn_id),
 running INTEGER NOT NULL DEFAULT 0 CHECK(running IN (0,1)),
 PRIMARY KEY(discussion,seq)
) STRICT;
CREATE INDEX discussion_active ON discussion_message(running) WHERE running=1;
-- 每个旧文件只导入一次。原文件保留在 chat 目录。
CREATE TABLE discussion_import(
 source TEXT PRIMARY KEY, digest TEXT NOT NULL, items INTEGER NOT NULL,
 files INTEGER NOT NULL, imported INTEGER NOT NULL
) STRICT;
CREATE TABLE discussion_usage(
 seq INTEGER PRIMARY KEY, source TEXT NOT NULL REFERENCES discussion_import(source),
 project TEXT NOT NULL, observed INTEGER NOT NULL,
 input INTEGER NOT NULL, output INTEGER NOT NULL, cost REAL NOT NULL
) STRICT;
-- 由讨论生成的任务。start 为 1 时，由服务接着准备工作树并执行，提交后归零。
CREATE TABLE discussion_task(
 task_id TEXT PRIMARY KEY, project TEXT NOT NULL, message_id TEXT NOT NULL UNIQUE,
 provider TEXT NOT NULL, model TEXT NOT NULL,
 start INTEGER NOT NULL DEFAULT 0 CHECK(start IN (0,1)),
 FOREIGN KEY(project,task_id) REFERENCES task
) STRICT;
