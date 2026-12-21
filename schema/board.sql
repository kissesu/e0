-- 本机本人看板授权。追加版本使旧窗口和旧游标同时失效。
CREATE TABLE IF NOT EXISTS board_grant(
 rev INTEGER PRIMARY KEY, project TEXT NOT NULL REFERENCES project(project_id),
 allowed INTEGER NOT NULL CHECK(allowed IN (0,1)),
 nonce TEXT NOT NULL DEFAULT (lower(hex(randomblob(16))))
) STRICT;
CREATE INDEX IF NOT EXISTS board_scope ON board_grant(project,rev);
CREATE VIEW IF NOT EXISTS readable_project AS
 SELECT p.*,g.rev,g.nonce FROM project p JOIN board_grant g
 ON g.rev=(SELECT max(rev) FROM board_grant WHERE project=p.project_id)
 WHERE g.allowed=1;
CREATE TRIGGER IF NOT EXISTS board_new AFTER INSERT ON project BEGIN
 INSERT INTO board_grant(project,allowed) VALUES(new.project_id,1);
END;
CREATE TRIGGER IF NOT EXISTS board_changed AFTER UPDATE OF scope_rev ON project
 WHEN new.scope_rev<>old.scope_rev BEGIN
 INSERT INTO board_grant(project,allowed)
 SELECT project,allowed FROM board_grant WHERE project=new.project_id ORDER BY rev DESC LIMIT 1;
END;
INSERT INTO board_grant(project,allowed)
 SELECT project_id,1 FROM project WHERE NOT EXISTS(SELECT 1 FROM board_grant WHERE project=project_id);

-- 只为允许投递的事件分配视图标识。内部事件不占分页名额。
CREATE TABLE IF NOT EXISTS board_event(
 project TEXT NOT NULL, seq INTEGER NOT NULL,
 event_id TEXT NOT NULL UNIQUE DEFAULT (lower(hex(randomblob(16)))),
 PRIMARY KEY(project,seq), FOREIGN KEY(project,seq) REFERENCES activity(project,seq)
) STRICT;
CREATE TRIGGER IF NOT EXISTS board_visible AFTER INSERT ON activity WHEN new.kind<>'internal' BEGIN
 INSERT INTO board_event(project,seq) VALUES(new.project,new.seq);
END;
INSERT INTO board_event(project,seq)
 SELECT project,seq FROM activity WHERE kind<>'internal' AND NOT EXISTS(
 SELECT 1 FROM board_event b WHERE b.project=activity.project AND b.seq=activity.seq);
