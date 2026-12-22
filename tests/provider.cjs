const fs = require('node:fs')
const path = require('node:path')
const { execFileSync } = require('node:child_process')

// 服务的 PATH 只含夹具，不含 node、用户安装的供应商程序或项目命令。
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
import json, os, sys, time
def answer(prompt):
    if model=='e3-direct':
        assert prompt=='仅回复合成回执，不使用工具。'
        return '最终回复'
    if model=='e3-managed':
        assert prompt.startswith('仅调用一次 layout 工具') and '合成偏好：布局保持紧凑' in prompt and '本次简报' in prompt
        return '最终回复'
    if not model.startswith('review-'):
        assert prompt=='合成输入'
        return '最终回复'
    data=json.loads(prompt.splitlines()[1])
    assert data['proof']['file']=='task.txt' and '受管候选' in data['append']
    verdict=model[7:]
    if verdict=='empty': return '通过'
    return json.dumps(dict(binding=data['binding'] if verdict!='old' else 'old',verdict=verdict if verdict!='old' else 'pass',evidence='task.txt 追加受管候选'))
def send(**event):
    print(json.dumps(event),flush=True)
assert 'ANTHROPIC_AUTH_TOKEN' not in os.environ and 'OPENAI_API_KEY' not in os.environ
if sys.argv[0].endswith('/codex'): assert 'ANTHROPIC_API_KEY' not in os.environ
subscription=sys.argv[0].endswith('/claude') and os.environ['PATH']=='/usr/bin:/bin'
if sys.argv[0].endswith('/claude') and not subscription: assert os.listdir(os.environ['PATH']) == ['claude']
if sys.argv[0].endswith('/codex') and os.getcwd()=='/':
    app='CODEX_HOME' in os.environ
    if app: assert os.environ['HOME']==os.environ['CODEX_HOME']
    for line in sys.stdin:
        m=json.loads(line)
        method=m['method']
        if method=='initialized':
            send(method='remoteControl/status/changed',emittedAtMs=123,params=dict(status='disabled'))
            send(method='account/updated',emittedAtMs=124,params=dict(authMode='chatgpt'))
            continue
        if method=='initialize': result=dict(userAgent='codex_cli_rs/mock')
        elif method=='account/login/start':
            assert app
            send(id=m['id'],result=dict(type='chatgpt',loginId='mock',authUrl='https://auth.openai.com/oauth/authorize?state=mock&redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback'))
            send(method='account/login/completed',params=dict(loginId='mock',success=True))
            continue
        elif method=='account/read':
            user='changed' if os.path.exists(os.path.join(os.environ['HOME'],'changed')) else 'offline'
            result=dict(account=dict(type='chatgpt',email='mock@invalid',planType='plus',accountId=user if app else 'terminal'))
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
    assert os.path.dirname(os.getcwd())==os.path.realpath(os.environ['HOME'])
else: assert os.getcwd() == os.path.realpath(os.environ['HOME'])
args=sys.argv[1:]
if sys.argv[0].endswith('/claude'):
    assert 'OPENAI_API_KEY' not in os.environ and 'ANTHROPIC_AUTH_TOKEN' not in os.environ
    if subscription:
        assert 'ANTHROPIC_API_KEY' not in os.environ and '--bare' not in args
        if not personal: assert os.environ['CLAUDE_CONFIG_DIR']==os.environ['HOME']
    else: assert os.environ['ANTHROPIC_API_KEY']=='fixture-not-a-credential' and '--bare' in args
    assert 'ELECTRON_RUN_AS_NODE' not in os.environ
    assert '--tools=' in args and '--strict-mcp-config' in args
    assert '--no-session-persistence' in args and '--include-partial-messages' in args
    assert '--permission-mode=dontAsk' in args and '--setting-sources=' in args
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
    if subscription: open('sent','x').close()
    ordinary='--allowedTools=mcp__rota__append_text' in args
    assert user['type']=='user' and (user['message']['content'].startswith('仅调用一次 append_text，向 task.txt') if ordinary else not model.startswith('review-') or '--allowedTools=mcp__rota__layout' not in args)
    reply='最终回复' if ordinary else answer(user['message']['content'])
    send(type='system',subtype='init',session_id='s',claude_code_version='2.1.353',model='other' if model=='wrong' else model)
    send(type='stream_event',uuid='u',parent_tool_use_id=None,session_id='s',event=dict(type='content_block_delta',delta=dict(type='text_delta',text='片段')))
    if ordinary or '--allowedTools=mcp__rota__layout' in args:
        name='append_text' if ordinary else 'layout'
        assert '--max-turns=2' in args
        block=dict(type='tool_use',id='call',name='mcp__rota__layout',input={'lineY':90})
        if ordinary: block.update(name='mcp__rota__append_text',input={'text':'受管候选  '+chr(10)+'末行' if model=='badtext' else '受管候选'})
        if model=='bounds': block['input']['path']='outside'
        if model=='order':
            send(type='result',session_id='s',result='提前',subtype='success',is_error=False)
        send(type='assistant',session_id='s',message=dict(model=model,content=[block]))
        def mcp(op,params,i):
            msg=dict(jsonrpc='2.0',method=op,params=params)
            if i!=2: msg['id']=i
            send(type='control_request',request_id=str(i),request=dict(subtype='mcp_message',server_name='rota',message=msg))
            res=json.loads(sys.stdin.readline())['response']
            assert res['subtype']=='success'
            return res['response']['mcp_response']['result']
        mcp('initialize',dict(protocolVersion='2025-06-18',capabilities={},clientInfo=dict(name='fixture',version='1')),1)
        mcp('notifications/initialized',{},2)
        assert [tool['name'] for tool in mcp('tools/list',{},3)['tools']]==[name]
        res=mcp('tools/call',dict(name=name,arguments=block['input']),4)
        if model=='duplicate': send(type='assistant',session_id='s',message=dict(model=model,content=[block]))
        assert not res.get('isError') and '宿主' in res['content'][0]['text']
    else:
        assert not any(a.startswith('--allowedTools') for a in args)
    if model=='idle': time.sleep(8)
    if model!='missing':
        block=dict(type='tool_use',id='call',name='mcp__rota__layout',input={'lineY':90}) if model=='tool' else dict(type='text',text=reply)
        send(type='assistant',session_id='s',message=dict(model='other' if model=='switch' else model,content=[block]))
    send(type='result',usage=dict(input_tokens=5,output_tokens=7,cache_read_input_tokens=11,cache_creation_input_tokens=13),total_cost_usd=0.000042,duration_ms=1,duration_api_ms=1,num_turns=1,session_id='else' if model=='foreign' else 's',result=reply,subtype='success',is_error=False)
    sys.stdin.read()
else:
    assert 'OPENAI_API_KEY' not in os.environ and 'ANTHROPIC_API_KEY' not in os.environ
    assert os.environ['PATH']=='/usr/bin:/bin'
    assert os.path.realpath(os.environ['CODEX_HOME'])==os.path.join(os.path.dirname(os.getcwd()),'codex-account')
    assert 'forced_login_method="chatgpt"' in args and 'mcp_servers={}' in args
    account=dict(type='chatgpt',email='mock@invalid',planType='plus',accountId='offline')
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
            assert (reads,limit_reads) in [(0,0),(1,2)]
            reads+=1
            send(method='remoteControl/status/changed',emittedAtMs=123,params=dict(status='disabled'))
            send(method='account/updated',emittedAtMs=124,params=dict(authMode='chatgpt'))
            if model.startswith('weekly-native'): account.pop('accountId',None)
            if model=='api-key': account=dict(type='apiKey')
            if model=='drift' and reads>1: account['accountId']='other'
            send(id=i,result=dict(account=account))
        elif m.get('method')=='account/rateLimits/read':
            assert reads==1
            limit_reads+=1
            w=dict(usedPercent=100 if model=='empty-quota' or (model=='resume' and not os.path.exists('../restored')) else 20,windowDurationMins=300,resetsAt=reset)
            limits=dict(limitId='codex',planType='plus',primary=w,secondary=dict(w,windowDurationMins=10080))
            if model=='resume':
                limits['primary']['resetsAt']=reset-855
                limits['secondary']['resetsAt']=reset-810
            if model=='missing-window' or os.path.exists('../missing-window'): del limits['secondary']
            if model=='different-plan': limits['planType']='team'
            if model=='expired': limits['primary']['resetsAt']=reset-901
            if limit_reads==2 and model=="window-change": limits["secondary"]["usedPercent"]=100
            result=dict(rateLimits=limits,accountId='offline')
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
        elif i==2:
            p=m['params']
            assert p['ephemeral'] and p['sandbox']=='read-only' and not p['config']['features']['shell_tool']
            managed='dynamicTools' in p
            ordinary=managed and p['dynamicTools'][0]['name']=='append_text'
            name='append_text' if ordinary else 'layout'
            if managed: assert [x['name'] for x in p['dynamicTools']]==[name]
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
            assert limit_reads==reads==2 and m['method']=='turn/start'
            with open('sent','a') as marker: marker.write('1')
            if model=='disconnect': break
            assert m['params']['input'][0]['text'].startswith('仅调用一次 append_text，向 task.txt') if ordinary else not managed or not model.startswith('review-')
            reply='最终回复' if ordinary else answer(m['params']['input'][0]['text'])
            send(id=3,result=dict(turn=dict(id='r')))
            if managed:
                p=dict(threadId='t',turnId='r')
                send(method='item/agentMessage/delta',params=dict(p,delta='片段'))
                args={'text':'受管候选  '+chr(10)+'末行' if model=='badtext' else '受管候选'} if ordinary else {'lineY':90}
                if model=='bounds': args['path']='outside'
                if model=='order': send(method='item/completed',params=dict(p,item=dict(type='agentMessage',text='提前')))
                tool=dict(p,callId='call',tool=name,arguments=args)
                send(id=7,method='item/tool/call',params=tool)
                continue
            for j,name in enumerate(['fileChange','commandExecution']):
                send(id=j+4,method='item/'+name+'/requestApproval',params={})
        elif i==7:
            assert m['result']['success']
            if model=='duplicate': send(id=8,method='item/tool/call',params=tool)
            if model=='idle': time.sleep(15)
            send(method='item/completed',params=dict(p,item=dict(type='agentMessage',text=reply)))
            send(method='turn/completed',params=dict(p,turn=dict(id='r',status='completed')))
            break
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
        elif m.get('method')!='initialized':
            raise AssertionError('非预期请求')
`,
    { mode: 0o700 },
  )
}
module.exports = { fixture }
