-- NULL 表示恢复继承。只保存白名单中的数值偏好，不接受凭据与授权。
CREATE TABLE setting_change(
 seq INTEGER PRIMARY KEY, project TEXT REFERENCES project(project_id),
 name TEXT NOT NULL, value INTEGER, changed INTEGER NOT NULL,
 source TEXT NOT NULL UNIQUE REFERENCES request(receipt_id)
) STRICT;
CREATE INDEX setting_latest ON setting_change(project,name,seq);
CREATE TABLE run_settings(
 turn_id TEXT PRIMARY KEY REFERENCES turn(turn_id), revision INTEGER NOT NULL,
 effective TEXT NOT NULL CHECK(json_valid(effective))
) STRICT;
CREATE TABLE model_meter(
 turn_id TEXT PRIMARY KEY REFERENCES turn(turn_id),
 observed INTEGER NOT NULL, input INTEGER, cached INTEGER, created INTEGER,
 output INTEGER, total INTEGER, estimate_usd_micro INTEGER
) STRICT;
CREATE TABLE relation_history(
 seq INTEGER PRIMARY KEY, project TEXT NOT NULL REFERENCES project(project_id),
 task TEXT NOT NULL, prior TEXT NOT NULL, action TEXT NOT NULL, observed INTEGER NOT NULL
) STRICT;
CREATE INDEX relation_project ON relation_history(project,seq);
INSERT INTO relation_history(project,task,prior,action,observed)
 SELECT project_id,task_id,prerequisite_id,'baseline',CAST(unixepoch('subsec')*1000 AS INTEGER) FROM dependency;
CREATE TRIGGER relation_added AFTER INSERT ON dependency BEGIN
 INSERT INTO relation_history(project,task,prior,action,observed)
 VALUES(NEW.project_id,NEW.task_id,NEW.prerequisite_id,'add',CAST(unixepoch('subsec')*1000 AS INTEGER));
END;
CREATE TRIGGER relation_removed AFTER DELETE ON dependency BEGIN
 INSERT INTO relation_history(project,task,prior,action,observed)
 VALUES(OLD.project_id,OLD.task_id,OLD.prerequisite_id,'remove',CAST(unixepoch('subsec')*1000 AS INTEGER));
END;
CREATE TRIGGER relation_identity BEFORE UPDATE OF project_id,task_id,prerequisite_id ON dependency
 BEGIN SELECT RAISE(ABORT,'依赖改向需先删除原关系'); END;
