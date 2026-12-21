-- 分组只负责展示，不参与硬依赖的可达性判断。
CREATE TABLE IF NOT EXISTS task_group(
 project_id TEXT, task_id TEXT, parent_id TEXT NOT NULL,
 PRIMARY KEY(project_id,task_id),
 FOREIGN KEY(project_id,task_id) REFERENCES task,
 FOREIGN KEY(project_id,parent_id) REFERENCES task
) STRICT;
CREATE TRIGGER IF NOT EXISTS group_cycle BEFORE INSERT ON task_group
WHEN EXISTS(WITH RECURSIVE ancestors(id) AS (
 SELECT NEW.parent_id UNION SELECT g.parent_id FROM task_group g
 JOIN ancestors a ON a.id=g.task_id WHERE g.project_id=NEW.project_id
) SELECT 1 FROM ancestors WHERE id=NEW.task_id)
BEGIN SELECT RAISE(ABORT,'父子分组不能形成回路'); END;
CREATE TRIGGER IF NOT EXISTS group_immutable BEFORE UPDATE ON task_group
BEGIN SELECT RAISE(ABORT,'请删除后重建分组'); END;

-- 当前演练每次交付绑定一个独立样例和一次基线测试。
CREATE VIEW IF NOT EXISTS tested_layout AS
SELECT x.project_id,x.candidate_id,x.test_id,b.ref
FROM test x JOIN baseline b ON b.project_id=x.project_id AND b.check_id=x.baseline_id
WHERE x.result='pass' AND b.capability='layout' AND b.result='reproduced'
 AND b.evidence_id=x.evidence_id AND b.check_id=x.test_id;

CREATE VIEW IF NOT EXISTS current_delivery AS
SELECT t.project_id,t.task_id,t.head_rev,d.delivery_id,d.actual_ref
FROM task t JOIN attempt a USING(project_id,task_id)
JOIN candidate c USING(project_id,attempt_id)
JOIN delivery d USING(project_id,candidate_id)
JOIN tested_layout x USING(project_id,candidate_id,test_id)
JOIN operation o ON o.attempt_id=a.attempt_id AND o.candidate=c.candidate_id
WHERE t.status='delivered' AND t.head_rev=a.revision AND a.state='closed'
 AND o.stage IN ('cleanup','held','done') AND d.delivery_id=a.attempt_id
 AND d.actual_ref=c.head_ref AND x.ref=c.base_ref;
