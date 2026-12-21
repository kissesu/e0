const fs = require('node:fs')
const path = require('node:path')
const { execFileSync } = require('node:child_process')

// 服务的 PATH 只含夹具，不含 node、用户安装的供应商程序或项目命令。
function fixture(dir, provider) {
  const python = execFileSync('python3', ['-c', 'import sys;print(sys.executable)'], {
    encoding: 'utf8',
  }).trim()
  fs.writeFileSync(
    path.join(dir, provider),
    `#!${python} -I
import json, os, sys, time
def answer(prompt):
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
assert os.listdir(os.environ['PATH']) == [os.path.basename(sys.argv[0])]
assert os.getcwd() == os.path.realpath(os.environ['HOME'])
args=sys.argv[1:]
if sys.argv[0].endswith('/claude'):
    assert os.environ['ANTHROPIC_API_KEY']=='fixture-not-a-credential' and 'OPENAI_API_KEY' not in os.environ
    assert 'ELECTRON_RUN_AS_NODE' not in os.environ
    assert '--tools=' in args and '--bare' in args and '--strict-mcp-config' in args
    assert '--no-session-persistence' in args and '--include-partial-messages' in args
    assert '--permission-mode=dontAsk' in args and '--setting-sources=' in args
    model=next(a.split('=',1)[1] for a in args if a.startswith('--model='))
    init=json.loads(sys.stdin.readline())
    assert init['request']['subtype']=='initialize'
    send(type='control_response',response=dict(subtype='success',request_id=init['request_id'],response={}))
    user=json.loads(sys.stdin.readline())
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
    assert os.environ['OPENAI_API_KEY']=='fixture-not-a-credential' and 'ANTHROPIC_API_KEY' not in os.environ
    assert args[0]=='app-server' and 'stdio://' in args
    for line in sys.stdin:
        m=json.loads(line)
        i=m.get('id')
        if i==1:
            send(id=1,result={})
        elif i==2:
            p=m['params']
            assert p['ephemeral'] and p['sandbox']=='read-only' and not p['config']['features']['shell_tool']
            managed='dynamicTools' in p
            ordinary=managed and p['dynamicTools'][0]['name']=='append_text'
            name='append_text' if ordinary else 'layout'
            if managed: assert [x['name'] for x in p['dynamicTools']]==[name]
            model=p['model']
            send(id=2,result=dict(thread=dict(id='t'),model='other' if model=='wrong' else model))
        elif i==3:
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
`,
    { mode: 0o700 },
  )
}
module.exports = { fixture }
