-- 连接级扩展，保留格式 3 的持久视图和布局验收条件。
CREATE TEMP VIEW current_delivery AS
SELECT * FROM main.current_delivery
UNION ALL
SELECT t.project_id,t.task_id,t.head_rev,d.delivery_id,d.actual_ref
FROM task t JOIN attempt a USING(project_id,task_id)
JOIN candidate c USING(project_id,attempt_id)
JOIN delivery d USING(project_id,candidate_id)
JOIN merge_fact m USING(project_id,candidate_id,actual_ref)
JOIN test x USING(project_id,candidate_id,test_id)
JOIN baseline b ON b.project_id=x.project_id AND b.check_id=x.baseline_id
JOIN operation o ON o.attempt_id=a.attempt_id AND o.candidate=c.candidate_id
WHERE t.status='delivered' AND t.head_rev=a.revision AND a.state='closed'
 AND o.stage IN ('cleanup','held','done') AND d.delivery_id=a.attempt_id
 AND c.policy_id='ordinary' AND c.policy_rev=1 AND d.actual_ref=c.head_ref
 AND x.test_id=a.attempt_id AND x.result='pass' AND b.capability='text-append'
 AND b.result='verified' AND b.ref=c.base_ref AND b.evidence_id=x.evidence_id
 AND b.check_id=x.test_id AND m.decision_id IS NOT NULL AND d.decision_id IS NOT NULL;
