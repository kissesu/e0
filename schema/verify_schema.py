"""在全新的临时目录执行。只依赖 Python 标准库与支持 STRICT 和 subsec 的 SQLite。"""
import sqlite3
import tempfile
from pathlib import Path
from contextlib import closing

base=Path(__file__).resolve().parent
passed=[]
def check(label,ok):
    if not ok: raise AssertionError(label)
    passed.append(label)

def reject(label,op):
    try:op()
    except sqlite3.IntegrityError:check(label,True)
    else:raise AssertionError(label+' 未被拒绝')

def open_db(path):
    c=sqlite3.connect(path,timeout=.15,isolation_level=None)
    c.execute('PRAGMA foreign_keys=ON')
    c.execute('PRAGMA synchronous=FULL')
    c.execute('PRAGMA recursive_triggers=ON')
    return c

def create(folder,name):
    c=open_db(folder/(name+'.db'))
    c.executescript((base/(name+'.sql')).read_text(encoding='utf-8'))
    check(name+' 外键与日志',c.execute('PRAGMA foreign_keys').fetchone()[0] and c.execute('PRAGMA journal_mode').fetchone()[0]=='wal')
    for table, in c.execute("SELECT name FROM sqlite_schema WHERE type='table'").fetchall():
        first=c.execute('pragma table_info("'+table+'")').fetchone()[1]
        for q in ['INSERT INTO "'+table+'" DEFAULT VALUES','DELETE FROM "'+table+'"','UPDATE "'+table+'" SET "'+first+'"=NULL']:
            c.execute('EXPLAIN '+q)
    for view, in c.execute("SELECT name FROM sqlite_schema WHERE type='view'").fetchall():
        c.execute('SELECT * FROM "'+view+'"').fetchall()
    check(name+' 全表语句编译',True)
    return c

def run(folder):
    c=create(folder,'main')
    p=create(folder,'privacy')
    d=create(folder,'drafts')
    def one(q):return c.execute(q).fetchone()[0]
    def no(label,q):reject(label,lambda:c.execute(q))
    check('空库零任务',one('select count(*) from task')==0)
    c.executescript("""
    insert into root values('r',1,'L',1);
    insert into build values('v1','d','w','s','stable','1');
    insert into instance values('r',1,'stable','dir','1','v1');
    insert into actor values('me','r','local','owner','verified',1),('reviewer','r','test','review','agent',1);
    insert into project values('A','repo1','同名',1),('B','repo2','同名',1);
    insert into control(project_id,control_rev,owner) values('A',1,'me'),('B',1,'me');
    insert into goal values('A','g',1,null,null,'src','me',null,'confirmed'),('B','g',1,null,null,'src','me',null,'confirmed');
    insert into model values('run','executor','one','one','模拟',null),('ind','review','two','two','模拟',null);
    insert into blob values('file','A','me','digest',1,'evidence',1),('other','B','me','other',1,'evidence',1);
    insert into policy values('policy',1,'trusted','kernel','ok',1);
    begin;
    insert into bot values('x','r','general','通用',1,'enabled',1),('y','r','domain','研究',1,'enabled',1);
    insert into bot_revision select bot_id,1,'职责','项目内',null,'me','新建' from bot;
    commit;
    insert into bot_project values('A','x',1,1,'研究',null,'active'),('A','y',1,1,'研究',null,'active'),('B','x',1,1,'研究',null,'active');
    insert into bot_control select project_id,bot_id,scope_rev,1,0,'me' from bot_project;
    insert into bot_context select project_id||bot_id,project_id,bot_id,scope_rev,1 from bot_project;
    """)
    check('停派默认值',one('select sum(pilot_enabled) from control')==0)
    check('多对多',one('select count(*) from live_bot_context')==3)
    no('同项目绑定防重',"insert into bot_project values('A','x',2,1,'重复',null,'active')")
    no('跨项目责任',"insert into goal values('B','n',1,'y',1,'s','me',null,'confirmed')")
    c.execute("insert into bot_control values('A','x',1,2,1,'me')")
    check('项目内暂停不波及其他绑定',set(c.execute('select bot_ctl_ref from live_bot_context'))=={('Ay',),('Bx',)})
    c.execute("insert into bot_control values('A','x',1,3,0,'me')")
    check('恢复不复活旧控制权',one("select count(*) from live_bot_context where bot_ctl_ref='Ax'")==0)
    c.execute("insert into bot_context values('Ax3','A','x',1,3)")
    for k in range(1,15):
        c.execute("insert into request values(?,'r','A','me','t',?,null,'hash',null)",('r'+str(k),str(k)))
    no('收据去重',"insert into request values('z','r','A','me','t','1',null,'other',null)")
    c.execute("insert into request values('z','r','B','me','t','1',null,'other',null)")
    check('独立项目可同号',one("select count(*) from request where request_id='1'")==2)
    c.executescript("""
    insert into finding values('f','A','x',null,'issue',null,'布局','open');
    insert into proposal(proposal_id,project_id,finding_id,bot_id,scope_rev,goal_id,goal_rev) values('pro','A','f','x',1,'g',1);
    insert into decision(decision_id,actor_id,project_id,action,target_digest,expiry,uses) values('ad','me','A','adopt','pro',4102444800000,1);
    insert into decision_use values('ad',1,'r1','A','adopt',null,'pro',2);
    begin immediate;
    insert into task values('A','t',1,1,'ready','pro',1);
    insert into revision values('A','t',1,'g',1,'换行','scope','ok','me');
    update proposal set adopter='me',task_id='t',decision_id='ad',consumed_at=3 where proposal_id='pro';
    insert into event values('r','project','A',1,1,'t',1,'ui',null,null);
    insert into outbox values('r','project','A',1,'plan','pending',0,0);
    commit;
    """)
    check('提案采用与通知同事务',one('select count(*) from outbox')==1)
    no('不能重复采用',"update proposal set consumed_at=4 where proposal_id='pro'")
    no('任务缺交付证据',"update task set status='delivered'")
    no('不完整目标引用',"insert into revision values('A','t',2,'g',null,'t','s','a','me')")
    no('旧修订只追加',"update revision set scope='扩大'")
    for k in [2,3]:
        c.executescript(f"""begin;insert into task values('A','t{k}',{k},1,'pending',null,1);
        insert into revision values('A','t{k}',1,null,null,'t','s','ok','me');commit;""")
    c.executescript("""insert into dependency values('A','t3','t2',null,'open',null),('A','t2','t',null,'open',null);""")
    no('三节点环',"insert into dependency values('A','t','t3',null,'open',null)")
    no('依赖自环',"insert into dependency values('A','t','t',null,'open',null)")
    no('改边绕过',"update dependency set prerequisite_id='t3'")
    c.execute("insert into bot_role values('A','t',1,'x',1,1,1,'lead','active')")
    no('双主责',"insert into bot_role values('A','t',1,'y',1,1,1,'lead','active')")
    def attempt(id,rev,mode='auto',ref='Ax3'):
        return f"insert into attempt values('{id}','A','t',1,{rev},1,'run','{ref}','claimed','{mode}')"
    no('关闭时禁止自动派发',attempt('a',1))
    c.execute('begin');c.execute(attempt('manual',1,'manual'))
    check('允许手工',one('select count(*) from attempt')==1);c.execute('rollback')
    c.execute("insert into control values('A',2,1,1,'me')")
    no('项目暂停也拦手动',attempt('a',2,'manual'))
    c.execute("insert into control values('A',3,1,0,'me')")
    no('旧控制拒绝',attempt('a',1,'manual'))
    no('旧 Bot 决定失效',attempt('a',3,'auto','Ax'))
    c.execute(attempt('a',3))
    with closing(open_db(folder/'main.db')) as c2:
        reject('第二连接重复领取',lambda:c2.execute(attempt('a2',3)))
    c.execute("insert into lease values('l','A','a',1,'worker','code',4102444800000,null)")
    no('持有租约无法换代',"update attempt set writer_epoch=2")
    no('凭空多写者',"insert into lease values('l2','A','a',1,'other','code',4102444800000,null)")
    c.executescript("""
    update task set status='running' where task_id='t';
    update attempt set state='running';
    insert into session values('s','A','x',1,'a','agent','worker','run',1);
    insert into turn values('turn','A','s',1,null,'open',null);
    insert into message values('msg','A','s','2','r2',null,'turn',1,'file','queued','skip',1);
    insert into message_part values('A','msg',1,1,'image','file');
    update message set delivery_state='sending';
    update message set delivery_state='unknown';
    """)
    no('未知投递不重发',"update message set delivery_state='queued'")
    no('不偷换本轮不用',"update message set recall_mode='use'")
    no('在途附件不可追加',"insert into message_part values('A','msg',1,2,'image','file')")
    c.executescript("""
    update message set delivery_state='queued',negative_proof='未送达';
    """)
    no('跨项目附件',"insert into message_part values('A','msg',1,2,'image','other')")
    c.executescript("""
    update message set delivery_state='sending',negative_proof=null;
    update message set delivery_state='accepted';
    insert into chunk values('turn','text',1,'executor','ptr',0,1);
    """)
    no('重复流式分片',"insert into chunk values('turn','text',1,'executor','ptr',0,2)")
    c.executescript("""
    update message set delivery_state='completed';
    update turn set final_id='msg',state='done';
    insert into baseline values('base','A','test','ref','ok','file');
    insert into candidate values('c','A','a',1,'base','head','policy',1,'scope',1),('old','A','a',1,'base','old','policy',1,'scope',1);
    insert into review values('rev','A','c','reviewer','ind',null,0,'running',2),('bad','A','old','reviewer','ind',null,0,'running',2);
    update review set verdict='incomplete' where review_id='bad';
    insert into review_step values('rev',1,'p1',1);
    """)
    c.close();c=open_db(folder/'main.db')
    check('重启可见逐页复核进度',one("select count(*) from review_step join review using(review_id) where verdict='running'")==1)
    finish="update review set model_proof='proof',verdict='owner',covered=1 where review_id='rev'"
    no('缺页不得定稿',finish)
    no('不得超页',"insert into review_step values('rev',3,'p3',3)")
    c.execute("insert into review_step values('rev',2,'p2',2)")
    c.execute("insert into review_issue values('rev',1,'位置','敏感','ref',null)")
    no('缺少模型证明不得定稿',finish.replace("model_proof='proof',",""))
    c.execute(finish)
    no('原意见保留',"delete from review_issue")
    no('禁止更改已定稿结论',"update review set verdict='pass' where review_id='rev'")
    c.execute("insert into review values('self','A','c','reviewer','run',null,0,'running',1)")
    c.execute("insert into review_step values('self',1,'x',1)")
    no('执行者不能冒充复核绑定',finish.replace("'rev'","'self'"))
    for kind in ['test','merge','accept']:
        c.execute("insert into decision values(?,'me','A',?,'hash','c','a',3,'Ax3',1,4102444800000,1,null)",(kind,kind))
    def consume(kind,r):return f"insert into decision_use values('{kind}',1,'r{r}','A','{kind}','c','hash',3)"
    no('缺单次测试许可',"insert into test values('tst','A','c','rev','base',null,'pass','file')")
    no('复核缺证拒绝',"insert into test values('tst','A','old','bad','base',null,'pass','file')")
    no('测试许可不能合入',"insert into decision_use values('test',1,'r3','A','merge','c','hash',3)")
    no('旧候选不能挪用',"insert into decision_use values('test',1,'r3','A','test','old','hash',3)")
    c.execute(consume('test',3))
    no('不能重复消费',consume('test',4))
    c.execute("insert into test values('tst','A','c','rev','base','test','pass','file')")
    c.execute(consume('merge',4))
    c.executescript("""
    insert into intent values('i','r4','merge','c','base','done');
    insert into merge_fact values('c','A','i','head',4,'merge');
    begin;
    insert into event values('r','project','A',2,1,'t',2,'ui',null,null);
    """)
    c.close();c=open_db(folder/'main.db')
    check('中断未提交不产生事件',one('select count(*) from event')==1)
    check('重启只补签收',one('select count(*) from merge_fact')==1 and one('select count(*) from delivery')==0)
    check('消息选择持久化',one("select recall_mode from message")=='skip')
    delivery="insert into delivery values('dl','A','c','head','tst','accept','r5')"
    no('合入许可不等于签收',delivery)
    c.execute('begin immediate');c.execute(consume('accept',5));c.execute(delivery)
    c.execute("update task set status='delivered' where task_id='t'");c.execute('commit')
    check('受保护交付登记',one("select count(*) from task where status='delivered'")==1)
    no('重复登记',delivery.replace("'dl'","'dl2'").replace("'r5'","'r6'"))
    no('候选结果不能错配',delivery.replace("'head'","'wrong'"))
    c.execute("update lease set revoked_at=5")
    no('旧租约不能复活',"update lease set revoked_at=null")
    c.execute("update attempt set state='closed'")
    no('测试许可只对应一次测试',"insert into test values('second','A','c','rev','base','test','pass','file')")
    with closing(open_db(folder/'main.db')) as reader:
        c.execute("begin immediate")
        c.execute("update task set priority=9 where task_id='t'")
        check('写入中只读快照不见脏数据',reader.execute("select priority from task where task_id='t'").fetchone()==(1,))
        try:reader.execute('begin immediate')
        except sqlite3.OperationalError as err:check('第二写者超时可识别',err.sqlite_errorcode==sqlite3.SQLITE_BUSY)
        else:raise AssertionError('异常并发写入')
        c.execute("rollback")
    import subprocess,sys
    code="""import os,sqlite3,sys
c=sqlite3.connect(sys.argv[1],isolation_level=None)
c.execute("pragma synchronous=full")
c.execute("update task set priority=2 where task_id='t'")
c.execute("begin immediate")
c.execute("update task set priority=9 where task_id='t'")
os._exit(43)"""
    c.close()
    result=subprocess.run([sys.executable,'-I','-c',code,str(folder/'main.db')],timeout=10)
    c=open_db(folder/'main.db')
    check('子进程异常退出仅恢复已提交修改',result.returncode==43 and one("select priority from task where task_id='t'")==2)
    c.execute("insert into revision values('A','t',2,'g',1,'新修订','scope','ok','me')")
    no('重开不能沿用签收',"update task set head_rev=2 where task_id='t'")
    c.execute("update task set head_rev=2,status='ready' where task_id='t'")
    check('重开保留原交付',one('select count(*) from delivery')==1)
    d.execute("insert into draft values('me','A','send','s','未发送','[]',1,10)")
    reject('草稿覆盖冲突',lambda:d.execute("update draft set text='并发覆盖'"))
    reject('草稿不可换目标',lambda:d.execute("update draft set target_id='y',revision=2"))
    c.executescript("""
    insert into memory_gate values('r','L',0,'isolated');
    insert into memory_partition values('pa','r','A',null,null,null),('pb','r','B',null,null,null);
    insert into memory_policy values('pa',1,1,1,null,30,'me'),('pb',1,1,1,null,30,'me');
    insert into capture_span values('pa',1,10,1,1),('pb',1,null,1,1);
    """)
    def src(id,role,num,scope='pa',binding='run',start=1):
        actor='me' if role=='owner' else None
        model=binding if role=='model' else None
        turn='turn' if role=='model' else None
        return "insert into memory_source values("+','.join('null' if x is None else repr(x) for x in (scope,id,1,'text',role,actor,model,'proof','item',turn,'1-3','digest','private','valid',start,num))+')'
    no('隔离时拒绝收录',src('owner','owner',1))
    no('不能跳过核对',"update memory_gate set state='rebuilding'")
    c.executescript("""update memory_gate set state='checking';
    update memory_gate set state='rebuilding';update memory_gate set state='ready';""")
    no('收录区间不重叠',"insert into capture_span values('pa',9,12,1,1)")
    no('不含右端点',src('late','test',10))
    no('回合不得跨项目',src('model','model',2,'pb'))
    no('模型作者必须匹配',src('model','model',2,binding='ind'))
    for i,role in enumerate(['owner','test','model','external'],1):c.execute(src(role,role,i))
    check('四种来源可分别追溯',one('select count(*) from current_source')==4)
    def prepare(id,kind,source,body='file'):
        c.execute("insert into memory values(?,1,?,'偏好',?,'trace',90,null,null,'pending',null)",(id,kind,body))
        c.execute("insert into memory_scope values(?,1,1,'pa','brief',null,null,'active')",(id,))
        c.execute("insert into memory_link values('pa',?,1,1,?,1,'support',1)",(id,source))
        return f"update memory set state='active' where memory_id='{id}'"
    no('网页不能代替本人',prepare('unsafe','preference','external'))
    no('模型回答不是事实依据',prepare('invented','fact','model'))
    no('正文不能越项目',prepare('cross','preference','owner','other'))
    c.execute(prepare('m','preference','owner'))
    c.execute(prepare('tested','fact','test'))
    c.execute(prepare('child','method','test'))
    no('跨项目不得原地共享',"insert into memory_scope values('m',1,2,'pb','brief',null,null,'active')")
    c.execute("insert into memory_dependency values('child',1,'m',1,null)")
    no('派生防环',"insert into memory_dependency values('m',1,'child',1,null)")
    c.execute("insert into memory_index values('pa',1,4,4,1,'current',null)")
    term="insert into memory_term values('pa',1,'词','owner',1,1)"
    c.execute(term)
    check('遗忘前可见三项',one('select count(*) from current_memory')==3)
    with closing(open_db(folder/'old.db')) as snapshot:c.backup(snapshot)
    p.execute("insert into privacy_root values('r',1,'L')")
    reject('独立记录不接受断档',lambda:p.execute("insert into privacy_epoch values('r',2,'L','digest','recorded',1)"))
    reject('独立记录不接受错误世代',lambda:p.execute("insert into privacy_epoch values('r',1,'old','digest','recorded',1)"))
    c.execute("update memory_gate set state='isolated'")
    p.executescript("""begin immediate;
    insert into privacy_epoch values('r',1,'L','digest','recorded',1);
    insert into privacy_log values('r',1,'a','pa','memory','m',null,null,4,'r6','me',2,'deny'),
    ('r',1,'b','pa','source','owner','1-3','match',4,'r6','me',2,'deny');
    commit;""")
    reject('拒绝删除独立记录',lambda:p.execute('delete from privacy_log'))
    c.close();p.close()
    p=open_db(folder/'privacy.db')
    rows=p.execute("select instance_id,epoch,item_id,scope,target_kind,target_ref,source_range,actor_id,requested_at,'pending',receipt_id,match_ref,source_seq from privacy_log").fetchall()
    check('跨库中断后独立禁用仍在',len(rows)==2)
    for name in ['main','old']:
        c=open_db(folder/(name+'.db'))
        c.execute("update memory_gate set state='isolated'")
        check(name+' 隔离读关闭',one("select count(*) from current_memory")==one("select count(*) from current_source")==0)
        c.execute("update memory_gate set state='checking'")
        c.execute('begin immediate')
        for _ in range(2):
            c.executemany('insert into "forget" values(?,?,?,?,?,?,?,?,?,?,?,?,?) on conflict(instance_id,epoch,item_id) do nothing',rows)
        check(name+' 重放幂等',one('select count(*) from "forget"')==2)
        c.execute("update memory_gate set state='rebuilding',applied_epoch=1")
        c.execute("delete from memory_term")
        c.execute("update memory_gate set state='ready'")
        c.execute(term.replace('owner','test'))
        c.execute("commit")
        check(name+' 禁用源和派生，保留独立事实',list(c.execute('select memory_id from current_memory'))==[('tested',)] and one("select count(*) from current_source where source_id='owner'")==0)
        no(name+' 旧来源不可改号重录',src('late','test',4))
        no(name+' 遗忘来源不可重复',src('owner','owner',8))
        no(name+' 过期索引不能写回',term)
        no(name+' 不能倒退进度',"update memory_gate set applied_epoch=0")
        c.execute("insert into memory_policy values('pa',2,0,0,null,30,'me')")
        no(name+' 关闭采集拦截迟到',src('later','test',5))
        check(name+' 关闭检索即时生效',one('select count(*) from current_memory')==0)
        c.execute("update memory_gate set state='abandoned'")
        no(name+' 弃用不可恢复',"update memory_gate set state='isolated'")
        c.close()
    check('恢复不覆盖草稿',d.execute('select text from draft').fetchone()==('未发送',))
    p.close();d.close()
    for name in ['main','old','privacy','drafts']:
        with closing(open_db(folder/(name+'.db'))) as c:
            check(name+' 完整性',one('pragma integrity_check')=='ok' and not c.execute('pragma foreign_key_check').fetchall())

if __name__=='__main__':
    with tempfile.TemporaryDirectory() as td:run(Path(td))
    print(f'SQLite {sqlite3.sqlite_version} 隔离验证通过，共 {len(passed)} 项。')
