-- 动作判定只追加。目标和命令已脱敏，正文、完整参数和凭据不入库，digest 只用于核对许可。
CREATE TABLE action_log(
 seq INTEGER PRIMARY KEY, project TEXT NOT NULL, task TEXT NOT NULL, revision INTEGER NOT NULL,
 attempt TEXT NOT NULL, provider TEXT NOT NULL, call TEXT NOT NULL,
 kind TEXT NOT NULL, target TEXT NOT NULL, command TEXT,
 outcome TEXT NOT NULL CHECK(outcome IN ('allow','ask','deny')),
 rule TEXT NOT NULL, reason TEXT NOT NULL, integrity TEXT NOT NULL,
 control INTEGER NOT NULL, digest TEXT NOT NULL, approvable INTEGER NOT NULL CHECK(approvable IN (0,1)),
 permit TEXT REFERENCES decision(decision_id), created INTEGER NOT NULL,
 CHECK(permit IS NULL OR outcome='allow'), CHECK(approvable=0 OR outcome='ask'),
 FOREIGN KEY(project,task,revision) REFERENCES revision
) STRICT;
CREATE INDEX action_task ON action_log(project,task,seq);
CREATE TRIGGER action_log_update BEFORE UPDATE ON action_log
 BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
CREATE TRIGGER action_log_delete BEFORE DELETE ON action_log
 BEGIN SELECT RAISE(ABORT,'历史记录只能追加'); END;
-- 本人按项目登记的命令，逐词完全一致才放行。
CREATE TABLE command_rule(
 id INTEGER PRIMARY KEY, project TEXT NOT NULL REFERENCES project(project_id),
 command TEXT NOT NULL CHECK(json_valid(command)), source TEXT NOT NULL REFERENCES request(receipt_id),
 added INTEGER NOT NULL, removed INTEGER
) STRICT;
CREATE UNIQUE INDEX command_active ON command_rule(project,command) WHERE removed IS NULL;
