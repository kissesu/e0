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
def send(**event):
    print(json.dumps(event),flush=True)
assert os.listdir(os.environ['PATH']) == [os.path.basename(sys.argv[0])]
assert os.getcwd() == os.path.realpath(os.environ['HOME'])
args=sys.argv[1:]
if sys.argv[0].endswith('/claude'):
    assert os.environ['ANTHROPIC_API_KEY']=='fixture-not-a-credential' and 'OPENAI_API_KEY' not in os.environ
    assert args[args.index('--tools')+1]=='' and '--bare' in args and '--strict-mcp-config' in args
    assert '--no-session-persistence' in args and '--include-partial-messages' in args
    assert args[args.index('--permission-mode')+1]=='dontAsk'
    model=args[args.index('--model')+1]
    assert sys.stdin.read()=='合成输入'
    send(type='system',subtype='init',session_id='s',model='other' if model=='wrong' else model)
    send(type='stream_event',session_id='s',event=dict(type='content_block_delta',delta=dict(type='text_delta',text='片段')))
    if model=='idle': time.sleep(8)
    if model!='missing':
        send(type='assistant',session_id='s',message=dict(model='other' if model=='switch' else model,content=[dict(type='tool_use' if model=='tool' else 'text')]))
    send(type='result',session_id='else' if model=='foreign' else 's',result='最终回复',subtype='success',is_error=False)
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
            model=p['model']
            send(id=2,result=dict(thread=dict(id='t'),model='other' if model=='wrong' else model))
        elif i==3:
            assert m['params']['input'][0]['text']=='合成输入'
            send(id=3,result=dict(turn=dict(id='r')))
            for j,name in enumerate(['fileChange','commandExecution']):
                send(id=j+4,method='item/'+name+'/requestApproval',params={})
        elif i in [4,5]:
            assert 'error' in m
            if i!=5: continue
            p=dict(threadId='t',turnId='r')
            for key in p:
                send(method='item/agentMessage/delta',params=dict(p,delta='错',**{key:'错'}))
            if model=='switch':
                send(method='model/rerouted',params=p)
            for n in range(20):
                send(method='item/agentMessage/delta',params=dict(p,delta='片段'+str(n)))
            if model=='idle': time.sleep(8)
            if model=='fixture': time.sleep(.45)
            if model!='missing':
                send(method='item/completed',params=dict(p,item=dict(type='agentMessage',text='最终回复')))
            send(method='turn/completed',params=dict(p,turn=dict(id='else' if model=='foreign' else 'r',status='completed')))
            break
`,
    { mode: 0o700 },
  )
}
module.exports = { fixture }
