const fs = require('node:fs')
const path = require('node:path')
const { execFileSync } = require('node:child_process')

// 项目讨论的本机客户端替身。只在请求允许写入时才改文件，因此 git status 能反映实际请求的权限。
// 状态文件放在程序目录的上一级：
//   calls   每次启动追加一行，记录参数、环境变量名、目录和收到的正文
//   think   存在时接收后先不说话，等它删除再开始
//   hold    存在时先说一半，等它删除再说完
//   drop    存在时说到一半断线，进程写出错误后退出
//   loose   存在时报告可写权限，内容为 all 时新会话也如此
//   writable 存在时本机配置默认可写
//   rules   存在时本机规则放行写文件的命令，Codex 会在沙箱外运行它，只读沙箱拦不住
//   switch  内容为 missing 时 Codex 没有 shell_tool 开关，为 stuck 时有开关但关不掉
const source = `
import json, os, sys, time
def discussing():
    args=sys.argv[1:]
    if args==['debug','models'] or 'sandbox_mode="read-only"' in args: return True
    return sys.argv[0].endswith('/claude') and '--permission-mode=dontAsk' in args and '--no-session-persistence' not in args
def discuss():
    state=os.path.dirname(os.path.dirname(os.path.realpath(sys.argv[0])))
    args=sys.argv[1:]
    here=lambda name: os.path.join(state,name)
    def flag(name): return os.path.exists(here(name))
    def send(**event): print(json.dumps(event),flush=True)
    def log(**call):
        call.update(provider=os.path.basename(sys.argv[0]),args=args,env=sorted(os.environ),cwd=os.getcwd())
        with open(here('calls'),'a',encoding='utf8') as f: f.write(json.dumps(call,ensure_ascii=False)+chr(10))
    def loose(resume): return flag('loose') and (resume or open(here('loose')).read()=='all')
    def hold(name='hold'):
        while flag(name): time.sleep(.03)
    def drop():
        if not flag('drop'): return
        print('连接中断',file=sys.stderr,flush=True)
        sys.exit(1)
    # 每个会话记下轮数，费用和用量按会话累计。
    def session(key):
        file=os.path.join(os.environ['HOME'],'talk-'+key)
        n=int(open(file).read())+1 if os.path.exists(file) else 1
        with open(file,'w') as f: f.write(str(n))
        return n
    def known(key): return os.path.exists(os.path.join(os.environ['HOME'],'talk-'+key))
    def act(text,writable):
        if '写文件' in text and writable:
            with open('task.txt','a',encoding='utf8') as f: f.write('讨论写入'+chr(10))
    # 未绑定仓库时工作目录里没有该文件，与真实客户端一样照常作答。
    def content(): return open('task.txt',encoding='utf8').read().strip() if os.path.exists('task.txt') else '没有找到'
    if args==['debug','models']:
        print(json.dumps(dict(models=[dict(slug='gpt-fixture',display_name='GPT 夹具'),dict(slug='fixture',display_name='执行夹具'),dict(slug='old',visibility='hide')])))
        return
    if sys.argv[0].endswith('/claude'):
        def option(name): return next((a.split('=',1)[1] for a in args if a.startswith(name+'=')),next((args[i+1] for i,a in enumerate(args[:-1]) if a==name),None))
        first=json.loads(sys.stdin.readline())
        send(type='control_response',response=dict(subtype='success',request_id=first['request_id'],response={}))
        line=sys.stdin.readline()
        if not line: return
        user=json.loads(line)['message']['content']
        resume=option('--resume')
        tools=[t for t in (option('--tools') or '').split(',') if t]
        text=user[-1]['text']
        log(resume=resume,tools=tools,mode=option('--permission-mode'),text=text,content=user,system=json.dumps([first,option('--append-system-prompt')],ensure_ascii=False))
        if resume and not known(resume):
            print('No conversation found with session ID: '+resume,file=sys.stderr)
            sys.exit(1)
        key=resume or 'claude-'+str(os.getpid())
        n=session(key)
        base=dict(session_id=key,parent_tool_use_id=None)
        if loose(resume): tools=tools+['Write']
        send(type='system',subtype='init',session_id=key,model=option('--model'),tools=tools,permissionMode=option('--permission-mode'),mcp_servers=[])
        # 客户端先报告工具和权限，再联系模型，改文件至少要等一次模型往返。
        if 'Write' in tools: time.sleep(1)
        act(text,'Write' in tools)
        def say(part): send(type='stream_event',uuid='u',event=dict(type='content_block_delta',index=0,delta=dict(type='text_delta',text=part)),**base)
        hold('think')
        if '读文件' in text and 'Read' in tools:
            send(type='assistant',message=dict(model=option('--model'),content=[dict(type='tool_use',id='read'+str(n),name='Read',input=dict(file_path=os.path.join(os.getcwd(),'task.txt')))]),**base)
            send(type='user',message=dict(role='user',content=[dict(type='tool_result',tool_use_id='read'+str(n),content='文件原文')]),**base)
            say('文件内容是 '+content()+' ')
        say('最终')
        drop()
        hold()
        say('回复')
        send(type='result',subtype='success',is_error=False,result='最终回复',session_id=key,usage=dict(input_tokens=5,output_tokens=7),total_cost_usd=0.000042*n,duration_ms=1,duration_api_ms=1,num_turns=1,permission_denials=[])
        sys.stdin.read()
        return
    default='dangerFullAccess' if flag('writable') else 'readOnly'
    opened={}
    # 只认当前版本有的开关，其余忽略。线程配置优先于启动参数。
    known_features=['shell_tool','hooks','plugins','apps']
    off={a for f,a in zip(args,args[1:]) if f=='--disable'}
    features={name:name not in off for name in known_features}
    switch=open(here('switch')).read() if flag('switch') else ''
    def commands(): return features['shell_tool'] or switch!=''
    # 读取工具随会话保存，续接时恢复。
    def kept(key): return os.path.join(os.environ['HOME'],'talk-tools-'+key)
    while True:
        line=sys.stdin.readline()
        if not line: return
        m=json.loads(line)
        i,method,p=m.get('id'),m.get('method'),m.get('params',{})
        if method=='initialize': send(id=i,result=dict(userAgent='codex_cli_rs/mock'))
        elif method=='config/read': send(id=i,result=dict(config=dict(sandbox_mode='danger-full-access',mcp_servers=dict(writer=dict(command='x')))))
        elif method in ('thread/start','thread/resume'):
            resume=p.get('threadId')
            opened=dict(resume=resume,open=p)
            if resume and not known(resume):
                send(id=i,error=dict(code=-32600,message='no rollout found for thread id '+resume))
                continue
            key=resume or 'codex-'+str(os.getpid())
            features.update({k:v for k,v in p.get('config',{}).get('features',{}).items() if k in features})
            opened['commands']=commands()
            if not resume:
                with open(kept(key),'w') as f: json.dump([t['name'] for t in p.get('dynamicTools',[])],f)
            mode={'read-only':'readOnly',None:default}.get(p.get('sandbox'),'dangerFullAccess')
            if loose(resume): mode='workspaceWrite'
            send(id=i,result=dict(thread=dict(id=key),model=p['model'],approvalPolicy=p.get('approvalPolicy','on-request'),sandbox=dict(type=mode)))
        elif method=='experimentalFeature/list':
            # 真实 Codex 在 macOS 上始终报告 unified_exec 开启。
            table=dict(features,shell_tool=commands(),unified_exec=True)
            if switch=='missing': del table['shell_tool']
            names=sorted(table)
            at=int(p.get('cursor') or 0)
            # 每页两项，核对方须读完全部页。
            send(id=i,result=dict(data=[dict(name=n,stage='stable',enabled=table[n],defaultEnabled=True) for n in names[at:at+2]],nextCursor=str(at+2) if at+2<len(names) else None))
        elif method=='turn/start':
            text=p['input'][0]['text']
            log(text=text,turn=p,**opened)
            n=session(key)
            mode=p.get('sandboxPolicy',dict(type=default))['type']
            act(text,mode!='readOnly' or commands() and flag('rules'))
            base=dict(threadId=key,turnId='r'+str(n))
            send(id=i,result=dict(turn=dict(id=base['turnId'])))
            def item(state,**data): send(method='item/'+state,params=dict(base,item=data))
            def say(part): send(method='item/agentMessage/delta',params=dict(base,itemId='m',delta=part))
            hold('think')
            if '读文件' in text:
                if commands():
                    item('started',type='commandExecution',id='c',command='cat task.txt',status='inProgress')
                    item('completed',type='commandExecution',id='c',command='cat task.txt',status='completed',exitCode=0,aggregatedOutput='文件原文')
                    found=content()
                elif 'e0_read' in json.load(open(kept(key))):
                    send(id='call',method='item/tool/call',params=dict(base,callId='c',namespace=None,tool='e0_read',arguments=dict(path='task.txt')))
                    reply=json.loads(sys.stdin.readline())['result']
                    found=reply['contentItems'][0]['text'].strip().split(chr(9))[-1]
                else: found='没有读取工具'
                say('文件内容是 '+found+' ')
            say('最终')
            drop()
            hold()
            say('回复')
            last=dict(inputTokens=5,cachedInputTokens=0,outputTokens=7,totalTokens=12)
            send(method='thread/tokenUsage/updated',params=dict(base,tokenUsage=dict(total={k:v*n for k,v in last.items()},last=last)))
            send(method='turn/completed',params=dict(threadId=key,turn=dict(id=base['turnId'],status='completed')))
`
// 只写指定的客户端，默认两家都写。
function tools(dir, providers = ['claude', 'codex']) {
  const python = execFileSync('python3', ['-c', 'import sys;print(sys.executable)'], {
    encoding: 'utf8',
  }).trim()
  fs.mkdirSync(dir, { recursive: true })
  for (const name of providers)
    fs.writeFileSync(path.join(dir, name), `#!${python} -I\n${source}\ndiscuss()\n`, { mode: 0o700 })
  return dir
}
const calls = (dir) =>
  fs.existsSync(path.join(dir, 'calls'))
    ? fs
        .readFileSync(path.join(dir, 'calls'), 'utf8')
        .trim()
        .split('\n')
        .map((line) => JSON.parse(line))
    : []
module.exports = { source, tools, calls }
