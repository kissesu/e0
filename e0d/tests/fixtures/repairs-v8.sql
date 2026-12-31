PRAGMA user_version=8;
WITH samples(id) AS (VALUES ('writer'),('review'),('unsigned'),('auto'),('signed'),('watch'),('ended'))
INSERT INTO problem_signals SELECT id,'regression',id,1,'follow',id,1 FROM samples;
INSERT INTO problems SELECT id,cluster,code,reproduce,id,id,2,1,'fixing','e0-self',1,1 FROM problem_signals;
INSERT INTO improvement_runs VALUES
 ('old-writer','writer','fixing','writers','writing','','',''),
 ('old-review','review','checking','','','reviewers','checking',''),
 ('old-unsigned','unsigned','awaiting','','','','','pending'),
 ('old-auto','auto','ready','','','','',''),
 ('old-signed','signed','ready','','','','','approved'),
 ('old-watch','watch','observing','','','','',''),
 ('old-ended','ended','failed','','','','','');
UPDATE problems SET state=(SELECT stage FROM improvement_runs WHERE issue=problems.id);
UPDATE problems SET state='unresolved' WHERE id='ended';
INSERT INTO improvement_checks SELECT id,'old-review' FROM events ORDER BY seq LIMIT 1;

INSERT INTO groups(id,name,goal_id,creator,status,temporary,mission,workspace,created_at)
 VALUES('writers','旧修复','e0-self','core','active',1,'修复','',1),
       ('reviewers','旧验证','e0-self','core','active',1,'验证','',1);
INSERT INTO group_lifecycle(group_id,stage,task_id,author_id,reason,work_scope,steward,updated_at)
 VALUES('writers','preparing','writing','host','','','co-1',1),('reviewers','ready','checking','host','','','co-1',1);
INSERT INTO tasks(id,flow_id,goal_id,group_id,member_id,source,title,state,created_at,updated_at,origin,snapshot)
 VALUES('writing','writing','e0-self','writers','en-1','','旧修复','queued',1,1,'improvement',''),
       ('checking','checking','e0-self','reviewers','ve-1','','旧验证','running',1,1,'improvement','');
INSERT INTO jobs(id,task_id,member_id,kind,prompt,rev,created_at) VALUES('old-job','writing','en-1','delegate','',1,1);
INSERT INTO proposals(id,kind,author,reason,change,digest,nonce,generation,state,created_at)
 VALUES('pending','kernel','ve-1','','{}','','a',0,'pending',1),
       ('approved','kernel','ve-1','','{}','','b',0,'applied',1),
       ('manual','kernel','human','','{}','','c',0,'pending',1),
       ('batch','kernel','host','','{}','','d',0,'pending',1);
INSERT INTO release_permits VALUES('a','','old-auto',0),('b','','approved',0);
