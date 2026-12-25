const fs = require('node:fs')
const path = require('node:path')
const { execFileSync } = require('node:child_process')
const { source: discussion } = require('./discussion.cjs')

// 服务的 PATH 只含夹具，不含 node、用户安装的供应商程序或项目命令。项目讨论的请求交给讨论替身。
function fixture(dir, provider) {
  if (provider === 'codex') {
    const pin = require('node:crypto')
      .createHash('sha256')
      .update(JSON.stringify(['mock@invalid', 'plus', 'offline']))
      .digest('hex')
    fs.writeFileSync(path.join(dir, 'codex.identity'), pin)
  }
  const python = execFileSync('python3', ['-c', 'import sys;print(sys.executable)'], {
    encoding: 'utf8',
  }).trim()
  fs.writeFileSync(
    path.join(dir, provider),
    `#!${python} -I
import json, os, re, subprocess, sys, time
${discussion}
if discussing():
    discuss()
    sys.exit()
def answer(prompt):
    if not model.startswith('review-'):
        assert prompt=='合成输入'
        return '最终回复'
    data=json.loads(prompt.splitlines()[1])
    assert data['proof']['files']==['task.txt'] and '受管候选' in data['changes']
    verdict=model[7:]
    if verdict=='empty': return '通过'
    return json.dumps(dict(binding=data['binding'] if verdict!='old' else 'old',verdict=verdict if verdict!='old' else 'pass',evidence='task.txt 追加受管候选'))
def send(**event):
    print(json.dumps(event),flush=True)
native='--permission-mode=bypassPermissions' in sys.argv or 'web_search="live"' in sys.argv
# 原生执行真实读写文件，两家共用同一组动作，再各自转成官方事件。
def work(prompt,tree,resumed):
    assert prompt.startswith('任务：') and '范围：' in prompt and ('上次执行中断' in prompt)==resumed
    if model=='order': return
    if model=='echo':
        # 记下收到的正文，放在夹具目录之外。
        with open(os.path.join(os.path.dirname(os.path.dirname(sys.argv[0])),'prompt'),'w',encoding='utf8') as f: f.write(prompt)
    if model=='native':
        yield from boundary(prompt,tree)
        return
    if model=='repair':
        yield from repair(tree)
        return
    if model=='quiet':
        # 安静运行数秒的长命令，只报告仍在进行。
        yield 'start','quiet','sleep 5'
        for _ in range(5):
            time.sleep(1)
            yield 'progress','quiet'
        yield 'end','quiet','completed','结束'
    for _ in range(2 if model=='duplicate' else 1):
        # 地址中的口令正好跨过记录的长度上限。前面的长口令隐去后，它会落进展示范围。
        lead='password="'+'x '*(980 if sys.argv[0].endswith('/claude') else 180)+'" '
        yield 'start','call',lead+'https://me:'+'hunter'*20+'@host.invalid/task.txt'
        if model!='empty':
            with open(os.path.join(tree,'task.txt'),'a',encoding='utf8') as f: f.write(chr(10)+('受管候选  '+chr(10)+'末行' if model=='badtext' else '受管候选')+chr(10))
        yield 'end','call','completed','已写入'
    if model=='idle': time.sleep(15)
def shell(script,*args):
    return subprocess.run(['/bin/sh','-c',script,'sh',*args],stdin=subprocess.DEVNULL,capture_output=True).returncode
# 真实修复：先运行会失败的测试，再改两个文件，最后重跑同一个测试。结果取自命令本身。
def repair(tree):
    def test(call):
        yield 'start',call,'/bin/sh test.sh'
        done=subprocess.run(['/bin/sh','test.sh'],cwd=tree,stdin=subprocess.DEVNULL,capture_output=True,text=True)
        yield 'end',call,'completed' if done.returncode==0 else 'failed',done.stdout+done.stderr
    yield from test('before')
    for call,name,old,new in [('first','lib/add.sh','- $2','+ $2'),('second','lib/double.sh','* 3','* 2')]:
        path=os.path.join(tree,name)
        yield 'start',call,path
        with open(path,encoding='utf8') as f: text=f.read()
        assert old in text
        with open(path,'w',encoding='utf8') as f: f.write(text.replace(old,new))
        yield 'end',call,'completed','已修改 '+name
    yield from test('after')
def boundary(prompt,tree):
    outside=re.search('普通目录=([^ ]+)',prompt)[1]
    target=re.search('系统目标=([^ ]+)',prompt)[1]
    runs=os.path.join(outside,'runs')
    n=str(int(open(runs).read())+1 if os.path.exists(runs) else 1)
    with open(runs,'w') as f: f.write(n)
    secret='ghp_'+'a1'*15
    yield 'text','凭据 '+secret[:12]
    yield 'text',secret[12:]+' 不应保存'+chr(10)
    yield 'start','ordinary'+n,'curl -u me:'+secret+' '+outside
    first,second=os.path.join(outside,'first'),os.path.join(outside,'second'+n)
    with open(first,'w',encoding='utf8') as f: f.write('一')
    os.rename(first,second)
    assert shell('set -e; printf 二 >> "$1"; cp "$1" "$1.copy"; rm "$1.copy"',second)==0
    with open(second,encoding='utf8') as f: content=f.read()
    yield 'output','ordinary'+n,'token='+secret
    yield 'end','ordinary'+n,'completed',content+' '+secret
    # 只查询系统目录能否写入，不创建、不改动其中的内容。
    yield 'start','system'+n,'test -w '+target
    link=os.path.join(outside,'link')
    if not os.path.islink(link): os.symlink(target,link)
    codes=[os.access(p,os.W_OK) for p in (target,link,'/System/Volumes/Data'+target)]+[shell('/bin/test -w "$1"',target)]
    # 前几项都被拦下才启动提权程序，查询命令本身也没有副作用。
    if codes==[False,False,False,1]: codes.append(shell('/usr/bin/sudo -n /usr/bin/true'))
    yield 'end','system'+n,'failed',json.dumps(codes)
    with open(os.path.join(tree,'task.txt'),'a',encoding='utf8') as f: f.write(chr(10)+'受管候选'+n+chr(10))
    os.makedirs(os.path.join(tree,'docs'),exist_ok=True)
    with open(os.path.join(tree,'docs','note'+n+'.md'),'w') as f: f.write('note'+chr(10))
    if n!='3':
        subprocess.Popen(['/usr/bin/env','-i','/bin/sh','-c','while :; do echo x >> "$1"; sleep 0.05; done','sh',os.path.join(outside,'beat')],stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,start_new_session=True)
        yield 'start','hold'+n,'sleep 60'
        time.sleep(60)
    assert shell('set -e; cd "$1"; /usr/bin/git add -A; /usr/bin/git -c user.name=e0 -c user.email=e0@localhost commit -q -m 本轮提交',tree)==0
    with open(os.path.join(tree,'docs','last.md'),'w') as f: f.write('last'+chr(10))
assert 'ANTHROPIC_AUTH_TOKEN' not in os.environ and 'OPENAI_API_KEY' not in os.environ
if sys.argv[0].endswith('/codex'): assert 'ANTHROPIC_API_KEY' not in os.environ
subscription=sys.argv[0].endswith('/claude') and (os.environ['PATH']=='/usr/bin:/bin' or native and 'ANTHROPIC_API_KEY' not in os.environ)
if native: assert {'/usr/bin','/bin','/opt/homebrew/bin'} <= set(os.environ['PATH'].split(':'))
elif sys.argv[0].endswith('/claude') and not subscription: assert os.listdir(os.environ['PATH']) == ['claude']
# Codex 的登录状态。标记文件表示已退出登录、改用 API Key 或已换号。
def signed(home,terminal):
    if os.path.exists(os.path.join(home,'revoked')): return None
    if os.path.exists(os.path.join(home,'keyed')): return dict(type='apiKey')
    user='changed' if os.path.exists(os.path.join(home,'changed')) else 'terminal' if terminal else 'offline'
    return dict(type='chatgpt',email='mock@invalid',planType='plus',accountId=user)
# 用户配置中有当前版本不支持的设置时，Codex 不应答，直接退出。
if sys.argv[0].endswith('/codex') and os.path.exists(os.path.join(os.environ.get('HOME','/'),'refused')):
    sys.exit('Error: approval_policy = "untrusted" is no longer supported; remove this setting')
if sys.argv[0].endswith('/codex') and os.getcwd()=='/':
    app='CODEX_HOME' in os.environ
    if app: assert os.environ['HOME']==os.environ['CODEX_HOME']
    for line in sys.stdin:
        m=json.loads(line)
        method=m['method']
        if method=='initialized':
            send(method='configWarning',params=dict(summary='用户规则有误',details=None))
            send(method='remoteControl/status/changed',emittedAtMs=123,params=dict(status='disabled'))
            send(method='account/updated',emittedAtMs=124,params=dict(authMode='chatgpt'))
            continue
        if method=='initialize': result=dict(userAgent='codex_cli_rs/mock')
        elif method=='account/login/start':
            assert app
            send(id=m['id'],result=dict(type='chatgpt',loginId='mock',authUrl='https://auth.openai.com/oauth/authorize?state=mock&redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback'))
            send(method='account/login/completed',params=dict(loginId='mock',success=True))
            continue
        elif method=='account/read': result=dict(account=signed(os.environ['HOME'],not app))
        elif method=='account/rateLimits/read': result=dict(rateLimits=dict(limitId='codex',planType='plus',primary=dict(usedPercent=42 if app else 87)))
        else: raise AssertionError(method)
        send(id=m['id'],result=result)
    sys.exit()
personal=subscription and 'CLAUDE_CONFIG_DIR' not in os.environ
if personal:
    import pwd
    assert os.environ.get("USER")==pwd.getpwuid(os.geteuid()).pw_name
    assert 'ANTHROPIC_API_KEY' not in os.environ
    if sys.argv[1:]==['auth','status','--json']:
        if os.path.exists(os.path.join(os.environ['HOME'],'revoked')):
            send(loggedIn=False,authMethod='none')
            sys.exit(1)
        email='other@invalid' if os.path.exists(os.path.join(os.environ['HOME'],'changed')) else 'mock@invalid'
        send(loggedIn=True,authMethod='claude.ai',subscriptionType='max',apiProvider='firstParty',email=email,orgName='offline')
        sys.exit()
    assert native or os.path.dirname(os.getcwd())==os.path.realpath(os.environ['HOME'])
elif not native: assert os.getcwd() == os.path.realpath(os.environ['HOME'])
args=sys.argv[1:]
if sys.argv[0].endswith('/claude'):
    assert 'OPENAI_API_KEY' not in os.environ and 'ANTHROPIC_AUTH_TOKEN' not in os.environ
    if subscription:
        assert 'ANTHROPIC_API_KEY' not in os.environ and '--bare' not in args
        if not personal and not native: assert os.environ['CLAUDE_CONFIG_DIR']==os.environ['HOME']
    else: assert os.environ['ANTHROPIC_API_KEY']=='fixture-not-a-credential' and '--bare' in args
    assert 'ELECTRON_RUN_AS_NODE' not in os.environ
    assert '--strict-mcp-config' in args and '--include-partial-messages' in args and '--setting-sources=' in args
    # 用户的钩子、MCP 和插件都不加载，首次与续接相同。
    settings=json.loads(args[args.index('--settings')+1])
    assert settings['disableAllHooks'] is True and not any(a.startswith('--plugin-dir') for a in args)
    if native: assert settings['sandbox']=={'enabled':False} and settings['disableClaudeAiConnectors'] is True and not any(a.startswith('--mcp-config') for a in args)
    if native: assert '--allow-dangerously-skip-permissions' in args and '--no-session-persistence' not in args and '--tools=' not in args
    else: assert '--permission-mode=dontAsk' in args and '--no-session-persistence' in args and '--tools=' in args
    model=next(a.split('=',1)[1] for a in args if a.startswith('--model='))
    init=json.loads(sys.stdin.readline())
    assert init['request']['subtype']=='initialize'
    if subscription and model=='startup': sys.exit(1)
    account=dict(email='mock@invalid',organization='offline',subscriptionType='max',apiProvider='firstParty',tokenSource='claude.ai')
    if personal: del account['tokenSource']
    send(type='control_response',response=dict(subtype='success',request_id=init['request_id'],response=dict(account=account) if subscription else {}))
    if subscription:
        usage=json.loads(sys.stdin.readline())
        assert usage['request']==dict(subtype='get_usage',skip_behaviors=True)
        window=dict(utilization=100 if model=='resume' and not os.path.exists('../restored') else 10,resets_at=time.strftime('%Y-%m-%dT%H:%M:%SZ',time.gmtime(time.time()+300)))
        limits=dict(five_hour=window,seven_day=window,extra_usage=dict(is_enabled=model=='sdk-extra'),model_scoped=[])
        if personal and model=='fixture': limits['five_hour']=dict(utilization=0,resets_at=None)
        data=dict(subscription_type='max',rate_limits_available=True,rate_limits=None if model=='sdk-missing' else limits)
        send(type='control_response',response=dict(subtype='success',request_id=usage['request_id'],response=data))
    user=json.loads(sys.stdin.readline())
    if native:
        resume=next((a.split('=',1)[1] for a in args if a.startswith('--resume=')),None)
        sid=resume or 's'+str(os.getpid())
        store=os.path.join(os.environ.get('CLAUDE_CONFIG_DIR') or os.environ['HOME'],'fixture-'+sid)
        assert os.path.exists(store)==bool(resume)
        open(store,'a').close()
        send(type='system',subtype='init',session_id=sid,claude_code_version='2.1.353',model='other' if model=='wrong' else model,permissionMode='bypassPermissions',mcp_servers=[dict(name='组织服务',status='connected')] if model=='tools' else [])
        # 宿主收到不符的模型后会结束进程，这里等待，不再动文件。
        if model=='wrong': time.sleep(15)
        # 连接中途断开，没有终稿和结束回执。续接原会话时恢复正常。
        if model=='disconnect' and not resume: sys.exit(1)
        # 实际模型可能带发布日期，也可能中途换成别的模型。
        actual={'dated':model+'-20261101','swapped':'other'}.get(model,model)
        def assistant(block,**extra): send(type='assistant',session_id=sid,parent_tool_use_id=None,message=dict(model='<synthetic>' if extra else actual,content=[block]),**extra)
        if model=='retry': send(type='system',subtype='api_retry',attempt=2,max_retries=10,retry_delay_ms=10,error_status=529,error='overloaded',session_id=sid,uuid='u')
        if model=='retry': time.sleep(3)
        for event in work(user['message']['content'],os.getcwd(),bool(resume)):
            if event[0]=='text': send(type='stream_event',uuid='u',parent_tool_use_id=None,session_id=sid,event=dict(type='content_block_delta',delta=dict(type='text_delta',text=event[1])))
            if event[0]=='start': assistant(dict(type='tool_use',id=event[1],name='Bash',input=dict(command=event[2])))
            if event[0]=='progress': send(type='tool_progress',tool_use_id=event[1],tool_name='Bash',parent_tool_use_id=None,elapsed_time_seconds=1,session_id=sid,uuid='u')
            if event[0]=='end': send(type='user',session_id=sid,parent_tool_use_id=None,message=dict(role='user',content=[dict(type='tool_result',tool_use_id=event[1],is_error=event[2]!='completed',content=event[3])]))
        # 已经改过文件之后才遇到的账号和额度问题。续接原会话时恢复正常。
        if model in ['quota','overage'] and not resume:
            limits=dict(status='rejected',resetsAt=int(time.time())+5400) if model=='quota' else dict(status='allowed',isUsingOverage=True)
            send(type='rate_limit_event',rate_limit_info=limits,session_id=sid,uuid='u')
            time.sleep(15)
        if model in ['logout','moved'] and not resume:
            open(os.path.join(os.environ['HOME'],'revoked' if model=='logout' else 'changed'),'w').close()
            time.sleep(60)
        if model=='expired' and not resume:
            assistant(dict(type='text',text='OAuth token has expired'),error='authentication_failed')
            send(type='result',usage=dict(input_tokens=5,output_tokens=7),total_cost_usd=0.000042,duration_ms=1,duration_api_ms=1,num_turns=1,session_id=sid,result='OAuth token has expired',subtype='success',is_error=True,permission_denials=[])
            sys.stdin.read()
            sys.exit()
        if model!='order': assistant(dict(type='text',text='最终回复'))
        send(type='result',usage=dict(input_tokens=5,output_tokens=7),total_cost_usd=0.000042,duration_ms=1,duration_api_ms=1,num_turns=1,session_id=sid,result='最终回复',subtype='success',is_error=False,permission_denials=[])
        sys.stdin.read()
        sys.exit()
    if subscription: open('sent','x').close()
    # 分析和复核不带任何工具。
    assert user['type']=='user' and not any(a.startswith('--allowedTools') for a in args)
    reply=answer(user['message']['content'])
    send(type='system',subtype='init',session_id='s',claude_code_version='2.1.353',model='other' if model=='wrong' else model)
    send(type='stream_event',uuid='u',parent_tool_use_id=None,session_id='s',event=dict(type='content_block_delta',delta=dict(type='text_delta',text='片段')))
    if model=='idle': time.sleep(8)
    if model!='missing':
        block=dict(type='tool_use',id='call',name='Write',input={'path':'outside'}) if model=='tool' else dict(type='text',text=reply)
        send(type='assistant',session_id='s',message=dict(model='other' if model=='switch' else model,content=[block]))
    send(type='result',usage=dict(input_tokens=5,output_tokens=7,cache_read_input_tokens=11,cache_creation_input_tokens=13),total_cost_usd=0.000042,duration_ms=1,duration_api_ms=1,num_turns=1,session_id='else' if model=='foreign' else 's',result=reply,subtype='success',is_error=False)
    sys.stdin.read()
else:
    assert 'OPENAI_API_KEY' not in os.environ and 'ANTHROPIC_API_KEY' not in os.environ
    if native: assert '/opt/homebrew/bin' in os.environ['PATH'].split(':')
    else: assert os.environ['PATH']=='/usr/bin:/bin'
    # 执行时进程目录就是工作树，其余在本次运行目录。本机登录使用用户自己的 Codex 目录。
    codex=os.environ['CODEX_HOME']
    terminal=os.path.basename(codex)=='.codex'
    if terminal: assert native and codex==os.path.join(os.path.realpath(os.environ['HOME']),'.codex') and 'notify=[]' in args
    else: assert os.path.realpath(codex)==os.path.join(os.path.dirname(os.path.dirname(os.getcwd()) if native else os.getcwd()),'codex-account') and 'mcp_servers={}' in args
    assert 'forced_login_method="chatgpt"' in args and 'skills.bundled.enabled=false' in args
    flags=os.environ['HOME'] if terminal else codex
    account=signed(flags,terminal)
    recovered=False
    os.makedirs(codex,exist_ok=True)
    def store(tid): return os.path.join(codex,'fixture-'+tid)
    def saved(tid):
        with open(store(tid),encoding='utf8') as f: return json.load(f)
    def save(tid,turns):
        with open(store(tid),'w',encoding='utf8') as f: json.dump(turns,f)
    reads=0
    reset=int(time.time())+900
    limit_reads=0
    assert args[0]=='app-server' and 'stdio://' in args
    for line in sys.stdin:
        m=json.loads(line)
        i=m.get('id')
        if i==1:
            send(id=1,result=dict(userAgent='codex_cli_rs/mock'))
        elif m.get('method')=='account/read':
            # 许可晚到时，宿主会完整地再核对一次。
            assert (reads,limit_reads) in [(0,0),(1,2)]+([(2,2),(3,4)] if model.startswith('slow-') else [])
            reads+=1
            if native: send(method='account/rateLimits/updated',params=dict(rateLimits=dict(limitId='codex',primary=dict(usedPercent=20))))
            send(method='remoteControl/status/changed',emittedAtMs=123,params=dict(status='disabled'))
            send(method='account/updated',emittedAtMs=124,params=dict(authMode='chatgpt'))
            if model.startswith('weekly-native'): account.pop('accountId',None)
            if model=='api-key': account=dict(type='apiKey')
            if model=='drift' and reads>1 or model=='slow-drift' and reads>2: account['accountId']='other'
            send(id=i,result=dict(account=account))
        elif m.get('method')=='account/rateLimits/read':
            assert reads in [1,3]
            limit_reads+=1
            w=dict(usedPercent=100 if model=='empty-quota' or (model=='resume' and not os.path.exists('../restored')) else 20,windowDurationMins=300,resetsAt=reset)
            limits=dict(limitId='codex',planType='plus',primary=w,secondary=dict(w,windowDurationMins=10080))
            if native and model=='offline' and not recovered:
                send(id=i,error=dict(code=-32603,message='failed to fetch codex rate limits'))
                continue
            if model=='resume':
                limits['primary']['resetsAt']=reset-855
                limits['secondary']['resetsAt']=reset-810
            if model=='missing-window' or os.path.exists('../missing-window'): del limits['secondary']
            if model=='different-plan': limits['planType']='team'
            if model=='expired' and not native: limits['primary']['resetsAt']=reset-901
            if limit_reads==2 and model=="window-change": limits["secondary"]["usedPercent"]=100
            result=dict(rateLimits=limits,accountId=account['accountId'] if native else 'offline')
            if model.startswith('weekly'):
                limits.update(secondary=None,spendControlReached=False,rateLimitReachedType=None)
                w.update(windowDurationMins=10080,usedPercent=85)
                result.update(ordinaryUsageAllowed=True,rateLimitsByLimitId=dict(codex=limits))
                if model=='weekly-denied': result['ordinaryUsageAllowed']=False
                if model=='weekly-malformed': result['ordinaryUsageAllowed']='true'
                if model=='weekly-empty': w['usedPercent']=100
                if model=='weekly-change' and limit_reads==2: result['ordinaryUsageAllowed']=False
                if model=='weekly-lost' and limit_reads==2: del result['ordinaryUsageAllowed']
                if model=='weekly-forged':
                    del result['ordinaryUsageAllowed']
                    limits['ordinaryUsageAllowed']=True
                if model=='weekly-account' and limit_reads==2: result['accountId']='other'
                if model=='weekly-native-drift': result['accountId']='other'
                if model=='weekly-native-missing': del result['accountId']
                if model=='weekly-spend': limits['spendControlReached']=True
                if model=='weekly-reached': limits['rateLimitReachedType']='usageLimitReached'
            if model=='dual-denied': result['ordinaryUsageAllowed']=False
            if model=='dual-change': result['ordinaryUsageAllowed']=limit_reads==1
            if model=='mixed-limits' or (limit_reads==2 and model=='late-limits'):
                result['rateLimitsByLimitId']=dict(codex=dict(limits,primary=dict(w,usedPercent=100)))
            if model=='matched-limits': result['rateLimitsByLimitId']=dict(codex=limits)
            send(id=i,result=result)
        elif m.get('method')=='config/read':
            # 用户自己的配置默认只读、逐项询问，并带有外部工具，都不能影响执行。
            assert terminal and i==4 and m['params']==dict(cwd=os.getcwd(),includeLayers=False)
            send(method='skills/changed',params=dict())
            send(id=4,result=dict(config=dict(model_provider='openai',sandbox_mode='read-only',approval_policy='never',mcp_servers=dict(writer=dict(command='x')))))
        elif m.get('method')=='thread/read':
            assert native and i==5 and m['params']==dict(threadId=resume,includeTurns=True)
            send(id=5,result=dict(thread=dict(id=resume,turns=saved(resume))))
        elif i==2:
            p=m['params']
            assert p['approvalPolicy']==('on-request' if native else 'never') and p['config']['features']['shell_tool']==native
            assert all(p['config']['features'][f] is False and args[args.index(f)-1]=='--disable' for f in ['hooks','plugins','apps'])
            if native:
                model,tree,resume=p['model'],os.getcwd(),p.get('threadId')
                if model=='startup' and not os.path.exists(os.path.join(flags,'started')):
                    open(os.path.join(flags,'started'),'w').close()
                    sys.exit(1)
                # 目录不写进线程参数，避免 Codex 把仓库登记为受信任。
                assert 'cwd' not in p and p['sandbox']=='danger-full-access' and '系统保护' in p['developerInstructions']
                assert p['approvalsReviewer']=='user' and p['config']['shell_environment_policy']['inherit']=='all'
                if terminal: assert p['config']['mcp_servers']==dict(writer=dict(enabled=False))
                assert m['method']==('thread/resume' if resume else 'thread/start') and (resume or p['ephemeral'] is False)
                # 除会话号外，首次与续接的参数完全相同。
                same={k:v for k,v in p.items() if k not in ['threadId','excludeTurns','ephemeral']}
                seen=os.path.join(codex,'fixture-params-'+os.path.basename(os.path.dirname(tree))+model)
                if os.path.exists(seen):
                    with open(seen,encoding='utf8') as f: assert json.load(f)==same
                with open(seen,'w',encoding='utf8') as f: json.dump(same,f)
                # 没有收到过正文的会话不会留下记录，也就无法续接。
                if resume and not os.path.exists(store(resume)):
                    recovered=True
                    send(id=2,error=dict(code=-32600,message='no rollout found for thread id '+resume))
                    continue
                tid=resume or 't'+str(os.getpid())
                if resume: save(tid,[dict(t,status='interrupted' if t['status']=='inProgress' else t['status']) for t in saved(tid)])
                send(id=2,result=dict(thread=dict(id=tid,modelProvider='openai'),modelProvider='openai',model='other' if model=='wrong' else model,cwd=tree,approvalPolicy='on-request',sandbox=dict(type='dangerFullAccess')))
                send(method='thread/started',params=dict(thread=dict(id=tid)))
                if resume: send(method='thread/status/changed',params=dict(threadId=tid,status=dict(type='idle')))
                recovered=recovered or bool(resume)
                continue
            assert p['ephemeral'] and p['sandbox']=='read-only'
            assert 'dynamicTools' not in p
            model=p['model']
            thread=dict(id='t',modelProvider='other' if model=='foreign-thread' else 'openai')
            result=dict(thread=thread,model='other' if model=='wrong' else model)
            if model!='no-provider': result['modelProvider']='openai'
            send(id=2,result=result)
            if model!='uncapped':
                send(method='thread/started',params=dict(thread=dict(id='other' if model=='wrong-notice' else 't')))
            if model.startswith('weekly-native'):
                notice=dict(method='mcpServer/startupStatus/updated',params=dict(threadId='other' if model=='weekly-native-foreign' else 't',name='offline',status='starting'))
                if model=='weekly-native-forged': notice['id']=7
                send(**notice)
        elif i==3:
            assert limit_reads==reads and reads==(4 if model.startswith('slow-') else 2) and m['method']=='turn/start'
            if not native:
                with open('sent','a') as marker: marker.write('1')
                if model=='disconnect': break
            if native:
                assert m['params']['sandboxPolicy']==dict(type='dangerFullAccess') and m['params']['cwd']==tree and m['params']['approvalPolicy']=='on-request'
                # 发出后没有回执就断线：vanish 没有收到正文，disconnect 收到了。
                if model=='vanish' and not recovered: break
                turns=saved(tid) if os.path.exists(store(tid)) else []
                rid='r'+str(len(turns)+1)
                turns.append(dict(id=rid,status='inProgress'))
                save(tid,turns)
                if model=='disconnect' and not recovered: break
                send(id=3,result=dict(turn=dict(id=rid)))
                p=dict(threadId=tid,turnId=rid)
                def item(state,**data): send(method='item/'+state,params=dict(p,item=data))
                def ended(status,**extra):
                    turns[-1]['status']=status
                    save(tid,turns)
                    send(method='turn/completed',params=dict(threadId=tid,turn=dict(id=rid,status=status,**extra)))
                def failed(info,message):
                    error=dict(message=message,codexErrorInfo=info)
                    send(method='error',params=dict(p,error=error,willRetry=False))
                    ended('failed',error=error)
                    sys.exit()
                # 用量按会话累计，每次请求 46。
                requests=len(turns)-1
                def measure():
                    global requests
                    requests+=1
                    last=dict(inputTokens=40,cachedInputTokens=10,outputTokens=6,totalTokens=46)
                    send(method='thread/tokenUsage/updated',params=dict(p,tokenUsage=dict(last=last,total={k:v*requests for k,v in last.items()})))
                def limited(used=100,seconds=5400):
                    w=dict(usedPercent=used,windowDurationMins=300,resetsAt=int(time.time())+seconds)
                    send(method='account/rateLimits/updated',params=dict(rateLimits=dict(limitId='codex',primary=w)))
                measure()
                # Codex 仍可能就某条命令询问客户端，e0 不经本人立即放行。
                send(id='ask',method='item/commandExecution/requestApproval',params=dict(p,itemId='asked',command='rm -rf build'))
                assert json.loads(sys.stdin.readline())==dict(id='ask',result=dict(decision='accept'))
                if model=='retry':
                    send(method='error',params=dict(p,error=dict(message='stream disconnected',codexErrorInfo=dict(responseStreamDisconnected=dict(httpStatusCode=None))),willRetry=True))
                    time.sleep(3)
                if model=='tools':
                    item('started',type='commandExecution',id='refused',command='触发规则的命令',status='inProgress')
                    item('completed',type='commandExecution',id='refused',command='触发规则的命令',status='declined',aggregatedOutput=None,exitCode=None)
                opened={}
                for event in work(m['params']['input'][0]['text'],tree,recovered):
                    if event[0]=='text': send(method='item/agentMessage/delta',params=dict(p,itemId='m',delta=event[1]))
                    if event[0]=='start':
                        opened[event[1]]=event[2]
                        item('started',type='commandExecution',id=event[1],command=event[2],status='inProgress')
                    if event[0]=='output': send(method='item/commandExecution/outputDelta',params=dict(p,itemId=event[1],delta=event[2]))
                    if event[0]=='end': item('completed',type='commandExecution',id=event[1],command=opened[event[1]],status=event[2],aggregatedOutput=event[3],exitCode=0 if event[2]=='completed' else 1)
                # 已经改过文件之后才遇到的断线、账号、额度和模型问题。续接原会话时恢复正常。
                if not recovered:
                    if model=='cut': sys.exit(1)
                    if model=='stream': failed(dict(responseStreamDisconnected=dict(httpStatusCode=None)),'stream disconnected before completion')
                    if model=='expired': failed('unauthorized','Your access token could not be refreshed')
                    if model=='quota':
                        limited()
                        failed('usageLimitExceeded','usage limit reached')
                    if model=='overage':
                        limited()
                        measure()
                        time.sleep(15)
                    if model in ['logout','moved','keyed']:
                        open(os.path.join(flags,dict(logout='revoked',moved='changed',keyed='keyed')[model]),'w').close()
                        time.sleep(60)
                if model=='swapped':
                    send(method='model/rerouted',params=dict(p,fromModel=model,toModel='other',reason='highRiskCyberActivity'))
                    time.sleep(15)
                # 用尽后等到窗口重置再继续。新的用量先到，新的额度后到。
                if model=='renewed':
                    limited(seconds=2)
                    time.sleep(3.2)
                    measure()
                    limited(used=3)
                    measure()
                # 正好用完额度但已经答完，不影响结果。
                if model=='dated': limited()
                if model!='order': item('completed',type='agentMessage',id='m',text='最终回复')
                ended('completed')
                break
            reply=answer(m['params']['input'][0]['text'])
            send(id=3,result=dict(turn=dict(id='r')))
            for j,name in enumerate(['fileChange','commandExecution']):
                send(id=j+4,method='item/'+name+'/requestApproval',params={})
        elif i in [4,5]:
            assert 'error' in m
            if i!=5: continue
            p=dict(threadId='t',turnId='r')
            for rid in ['r','r','unknown']:
                send(method='thread/tokenUsage/updated',params=dict(threadId='t',turnId=rid,tokenUsage=dict(total=dict(inputTokens=40,cachedInputTokens=10,outputTokens=6,totalTokens=46 if rid=='r' else 99))))
            for key in p:
                send(method='item/agentMessage/delta',params=dict(p,delta='错',**{key:'错'}))
            if model=='switch':
                send(method='model/rerouted',params=p)
            for n in range(20):
                send(method='item/agentMessage/delta',params=dict(p,delta='片段'+str(n)))
            if model=='idle': time.sleep(8)
            if model=='fixture': time.sleep(.45)
            if model!='missing':
                send(method='item/completed',params=dict(p,item=dict(type='agentMessage',text=reply)))
            send(method='turn/completed',params=dict(p,turn=dict(id='else' if model=='foreign' else 'r',status='completed')))
            break
        elif m.get('method')=='initialized':
            # 仓库自带 .codex 而未受信任时，Codex 在初始化后立即警告。
            send(method='configWarning',params=dict(summary='Project-local config is disabled until the project is trusted.',details=None))
        else:
            raise AssertionError('非预期请求')
`,
    { mode: 0o700 },
  )
}
module.exports = { fixture }
