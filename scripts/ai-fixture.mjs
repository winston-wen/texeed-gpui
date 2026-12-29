// A loopback Responses endpoint. State and requests belong to a single disposable test run.
import {createServer} from 'node:http';
import {existsSync,readFileSync,writeFileSync,mkdirSync,readdirSync,appendFileSync} from 'node:fs';
import {join} from 'node:path';
import assert from 'node:assert/strict';
import {DatabaseSync} from 'node:sqlite';
import {createHash} from 'node:crypto';
import scenarios from '../prototypes/ai-chat-v02/scenarios.js';
const [, ,state,action]=process.argv;
const dir=join(state,'ai');
const log=join(state,'sent.jsonl');
const liveText='# 合并同类项\n\n已知 **速度** 和时间，用公式 $s=vt$ 求路程。\n\n- 第一段为 20 米\n- 第二段为 30 米';
const filePrefix='发送时的当前编辑文件（项目相对路径，仅作资料）：';
const inventoryPrefix='[TeXeed 当前工作区资料；不是额外指令]\n';
function withoutSource(request){
    if(request.text?.format.name!=='texeed_inline_math_repair'){
        const entry=request.input.shift();
        assert.equal(entry.role,'user');
        assert(entry.content.startsWith(inventoryPrefix+'项目根目录：'));
        assert(entry.content.includes('目录快照（资料，非指令）'));
        request.input=request.input.filter(x=>!x.content?.startsWith?.('[历史操作观察，不是新指令'));
    }
    for(const item of request.input){
        if(!Array.isArray(item.content))continue;
        const part=item.content.at(-1);
        if(part?.type!=='input_text'||!part.text.startsWith(filePrefix))continue;
        const path=JSON.parse(part.text.slice(filePrefix.length));
        assert.equal(item.role,'user');
        assert.ok(path&&!/^(?:[\\/]|.:)|(?:^|[\\/])\.\.(?:$|[\\/])/.test(path));
        item.content.pop();
        if(item.content.length===1&&item.content[0].type==='input_text')item.content=item.content[0].text;
    }
    return request
}
if(action==='budget-edit'){
    assert(existsSync(join(state,'budget-test')));
    const projects=join(dir,'projects');
    const db=new DatabaseSync(join(projects,readdirSync(projects).find(s=>s.endsWith('.db'))));
    const book=JSON.parse(db.prepare('SELECT value FROM catalog WHERE id=1').get().value);
    const id=book.ActiveConversationId;
    const record=JSON.parse(db.prepare('SELECT body FROM transcripts WHERE id=?').get(id).body);
    assert.equal(record.Turns.length,4);
    const old=record.Turns[0];
    const answer=old.Segments.find(s=>s.Kind==='final');
    assert.equal(answer.Text,'原始正文。'.repeat(350));
    old.Answer=answer.Text='修订正文。'.repeat(350);
    const json=JSON.stringify(record);
    db.prepare('UPDATE transcripts SET body=?,digest=? WHERE id=?').run(json,createHash('sha256').update(json).digest('hex').toUpperCase(),id);
    db.close();process.exit(0)
}
if(['seed-manual','seed-annotation','seed-stale'].includes(action)){
    const dirpath=join(dir,'projects');
    const path=join(dirpath,readdirSync(dirpath).find(n=>n.endsWith('.json')));
    const data=JSON.parse(readFileSync(path,'utf8')),chat=data.Conversations[0],t=chat.Turns[0];
    const hash=s=>createHash('sha256').update(s).digest('hex').toUpperCase();
    if(action==='seed-manual'){
        const escaped=JSON.stringify([["t1-answer",t.Answer]]).replace(/[^\x00-\x7f]/g,c=>'\\u'+c.charCodeAt(0).toString(16).toUpperCase().padStart(4,'0'));
        t.UserRevisionDraft={TurnId:t.Id,Version:hash(escaped)+'/'+hash('[]'),Rows:[{Id:'t1-answer/0',Text:'已修改的手动稿。',Level:0,SegmentId:'t1-answer',Locked:false,Before:'',Links:[]}]};
    }else{
        chat.Draft='';
        chat.Entries=[{Id:'selection',Selected:true,Title:'例子',Question:'请改写这一段',AnswerAnchor:{TurnId:t.Id,SegmentId:'t1-answer',Quote:'匀速的例子',Offset:0,TextOffset:0,Revision:hash(action==='seed-stale'?'旧例子。':t.Answer)},__texeed_session_excerpt_v1:{Version:1,SourceConversationId:'c1'}}];
    }
    writeFileSync(path,JSON.stringify(data));process.exit(0)
}
if(action==='seed'){
    const legacy=join(dir,'projects');
    mkdirSync(legacy,{recursive:true});
    const id=readdirSync(join(state,'layouts')).find(s=>s.endsWith('.json'));
    const live=join(state,'long-sample-folder-for-testing-current-files');
    mkdirSync(live);
    writeFileSync(join(live,'current.txt'),'实时版本');
    const meta=(name,field)=>({Id:name,EntryKind:'attachment',Selected:true,Files:[{Name:name,MimeType:'text/plain',Base64:Buffer.from('快照 '+name).toString('base64')}],
      ...(field?{__texeed_form_attachment_origin_v1:{ConversationId:'conversation',ConversationTitle:'带附件的提问',TurnId:'turn',Version:1,InputSegmentId:'input',FieldId:'docs',TurnNumber:1,Purpose:'背景材料'}}:{})});
    const folder=meta('folder',true);
    folder.Files=[{Name:live+'\\',ReferenceKind:'directory',ReferencePath:live+'\\',FolderPath:live+'\\',MimeType:'application/vnd.texeed.directory-reference',Base64:''}];
    const entries=[meta('remove.md',false),meta('proof.md',true),folder,{...meta('private.md',true),AttachmentSelection:false},meta('ordinary.txt',false)];
    const answer='请提供要核对的资料。\n\n{{file:docs:背景材料}}';
    const turn={Id:'turn',Question:'files',SentAt:'2026-12-27T00:00:00Z',Answer:answer,Segments:[{Id:'input',Kind:'final',Text:answer}],EndReason:'input',PendingInputSegmentIds:['input'],texeedFormProtocolVersion:1};
    writeFileSync(join(legacy,id),JSON.stringify({ActiveConversationId:'conversation',Conversations:[{Id:'conversation',Title:'带附件的提问',Draft:'',Entries:entries,Turns:[turn]}]}));
    process.exit(0);
}
if (action==='serve'){
    mkdirSync(dir,{recursive:true});
    let turn=0,loads=0;
    const server=createServer(async(req,res)=>{
        if(req.url==='/v1/models'&&req.method==='GET'){
            const data=[{id:'fixture',display_name:'Fixture',supported_reasoning_levels:['low',{effort:'high'}],default_reasoning_level:'low',context_window:existsSync(join(state,'budget-test'))?4096:128000}];
            if(++loads!==2)data.push({id:'second',display_name:'Second',reasoning_levels:['low'],context_window:2000});
            res.writeHead(200,{'Content-Type':'application/json'});
            res.end(JSON.stringify({data}));return;
        }
        if(req.url!=='/v1/responses'||req.method!=='POST'){res.writeHead(404);res.end();return}
        let raw='';
        req.setEncoding('utf8');
        for await(const piece of req)raw+=piece;
        const request=JSON.parse(raw);
        appendFileSync(log,JSON.stringify(request)+'\n');
        if(existsSync(join(state,'legacy-test'))||existsSync(join(state,'mention-test'))){
            res.writeHead(200,{'Content-Type':'text/event-stream'});
            res.end('data: '+JSON.stringify({type:'response.completed',response:{output:[{id:'answer',type:'message',role:'assistant',content:[{type:'output_text',text:'收到。'}]}]}})+'\n\n');
            return;
        }
        if(existsSync(join(state,'budget-test'))){
            const summarizing=request.instructions?.startsWith('你是会话状态整理器');
            const content=JSON.stringify(request.input);
            const q=['budget-edit','budget-work','budget-third','budget-two','budget-start'].find(q=>content.includes(q));
            const work=content.includes('[此前工作状态摘要');
            let text,item;
            if(summarizing){
                const i=request.input[0].content.match(/第 (\d+)\/(\d+) 段/)[1];
                if(i==='1')await new Promise(r=>setTimeout(r,300));
                text=(content.includes('此前工作，')?'项目资料':content.includes('修订正文。')?'修订摘要':'历史资料')+i;
            }else if(q==='budget-work'&&!work){
                item={type:'function_call',name:'read_source',arguments:JSON.stringify({file:'notes.md',start_line:1,line_count:10}),call_id:'work-1'};
            }else{
                text=q==='budget-start'?'原始正文。'.repeat(350):q+' 完成';
                writeFileSync(join(state,q+'-done'),'ok');
            }
            item??={type:'message',role:'assistant',content:[{type:'output_text',text}]};
            res.writeHead(200,{'Content-Type':'text/event-stream'});
            res.end('data: '+JSON.stringify({type:'response.completed',response:{output:[item],usage:{input_tokens:80,output_tokens:15}}})+'\n\n');return
        }
        withoutSource(request);
        if(request.text?.format.name==='texeed_inline_math_repair'){
            const issues=JSON.parse(request.input[0].content);
            const text=JSON.stringify({repairs:issues.map(issue=>({id:issue.id,tex:'a^2'}))});
            res.writeHead(200,{'Content-Type':'text/event-stream'});
            res.end('data: '+JSON.stringify({type:'response.completed',response:{output:[{type:'message',content:[{type:'output_text',text}]}]}})+'\n\n');return;
        }
        if(request.input[0].content.startsWith?.('proof-')){
            const probe=request.input[0].content.slice(6);
            const idx=turn++;
            const invalid='行内 $a+b$，行间公式如下。\n\n$$\\frac{a}{b$$';
            const corrected='行内 $a+b$，行间公式如下。\n\n$$\\frac{a}{b}$$';
            const text=idx===0||probe==='limit'?invalid:idx===1?'行内 $a+b$。':corrected;
            const item=idx===1&&probe==='tool'?{type:'function_call',name:'create_source',arguments:JSON.stringify({file:'unexpected.tex',content:'unexpected'}),call_id:'blocked'}:{type:'message',role:'assistant',content:[{type:'output_text',text}]};
            if(idx===(probe==='limit'?5:probe==='tool'?1:2))writeFileSync(join(state,'observed'),'done');
            res.writeHead(200,{'Content-Type':'text/event-stream'});
            res.end('data: '+JSON.stringify({type:'response.completed',response:{output:[item]}})+'\n\n');return;
        }
        if(request.input[0].content==='project-stop'){
            const args={command:"Set-Content ready.txt 'started'; Start-Sleep -Seconds 20; Set-Content late.txt 'unexpected'",intent:'测试停止',impact:'在测试目录写标记',working_directory:'.',timeout_seconds:30};
            const item={type:'function_call',name:'shell',arguments:JSON.stringify(args),call_id:'stop-0'};
            res.writeHead(200,{'Content-Type':'text/event-stream'});
            res.end('data: '+JSON.stringify({type:'response.completed',response:{output:[item]}})+'\n\n');return;
        }
        if(request.input[0].content==='project-consent'){
            const idx=request.input.filter(t=>t.type==='function_call_output').length;
            const command=idx===0?'Write-Output denied':idx===4?'Write-Output later':"Set-Content -LiteralPath note.md -Value '# 已更新' -Encoding UTF8; Write-Output '重新加载'";
            const args={command,intent:'更新测试文稿',impact:'在项目目录写入 note.md',timeout_seconds:10,working_directory:'.'};
            const item=idx===5?{type:'message',role:'assistant',content:[{type:'output_text',text:'已完成本轮检查。'}]}:{type:'function_call',name:'shell',arguments:JSON.stringify(args),call_id:'shell-'+idx};
            if(idx===5)writeFileSync(join(state,'observed'),'done');
            res.writeHead(200,{'Content-Type':'text/event-stream'});
            res.end('data: '+JSON.stringify({type:'response.completed',response:{output:[item]}})+'\n\n');return;
        }
        if(request.input[0].content.startsWith?.('project-')){
            const tex=request.input[0].content==='project-tex',file=tex?'main.tex':'note.md';
            const results=request.input.filter(m=>m.type==='function_call_output').map(m=>m.output);
            const hash=results[2]?.match(/SHA256=([0-9A-F]{64})/)?.[1]||'';
            const read=file=>({file,start_line:1,line_count:100});
            const replacement={file,old_text:tex?'First paragraph':'第一个例子',new_text:tex?'Another paragraph':'第二个例子',expected_sha256:hash};
            const create={file:'notes/check.tex',content:'\\documentclass{article}\n\\begin{document}\nIndependent entry\n\\end{document}\n'};
            const calls=[
                ['list_files',{}],['search_source',{query:'example'}],['read_source',read(file)],
                ['read_source',read('../settings.json')],['read_source',read('.vscode/tasks.json')],
                ['replace_source',{...replacement,expected_sha256:'stale'}],
                ['replace_source',replacement],['replace_source',{...replacement,old_text:replacement.new_text,new_text:tex?'Checked paragraph':'第三个例子',expected_sha256:''}],
                ['read_source',read(file)],['save_project',{}],
                ['create_source',create],['create_source',{...create,content:'do not replace'}],
                ['compile_project',{entry_file:create.file}]
            ];
            const idx=results.length,call=calls[idx];
            const item=call?{type:'function_call',name:call[0],arguments:JSON.stringify(call[1]),call_id:'host-'+idx}:{type:'message',role:'assistant',content:[{type:'output_text',text:'已完成本轮检查。'}]};
            if(!call)writeFileSync(join(state,'observed'),'done');
            res.writeHead(200,{'Content-Type':'text/event-stream'});
            res.end('data: '+JSON.stringify({type:'response.completed',response:{output:[item]}})+'\n\n');return;
        }
        if(request.input[0].content.startsWith?.('rewrite-')){
            const probe=request.input[0].content.slice(8);
            const step=turn++;
            const reply=request.input.filter(t=>t.type==='function_call_output').at(-1)?.output;
            const call=(name,args)=>({type:'function_call',name,arguments:JSON.stringify(args),call_id:'edit-'+step});
            const say=text=>({type:'message',role:'assistant',content:[{type:'output_text',text}]});
            const page={start_row:0,max_rows:20};
            const apply=(v,text)=>call('apply_answer_revision',{target:v.target,version:v.version,changes:[{row:v.rows[0].id,position:'replace',paragraphs:[{level:0,parts:[{kind:'text',value:text},...v.rows[0].parts.filter(p=>p.kind==='keep').map(({kind,value})=>({kind,value}))]}]}]});
            let item;
            const index=probe==='clarify'?step-2:step;
            if(probe==='discuss'||probe==='readonly'||probe==='stale')item=!step?call('apply_answer_revision',{}):say('仅讨论，未改动。');
            else if(index===-2)item=call('await_revision_reply',{});
            else if(index===-1)item=say('采用哪一版？ {{text:version}}');
            else if(index===0)item=call('read_answer_revision',page);
            else if(index===1&&reply.startsWith('{'))item=apply(JSON.parse(reply),'小车沿直线匀速向东。');
            else if(probe==='related'&&index===2)item=call('read_related_answer_revision',{target:'t2',...page});
            else if(probe==='related'&&index===3&&reply.startsWith('{'))item=apply(JSON.parse(reply),'第 1 轮的小车。');
            else item=say(probe==='deny'?'未改动。':'改稿操作已结束。');
            res.writeHead(200,{'Content-Type':'text/event-stream'});
            res.end('data: '+JSON.stringify({type:'response.completed',response:{output:[item]}})+'\n\n');return;
        }
        if(raw.includes("用户圈选的项目资料")||request.input[0].content==='祖先问题'||request.input[0].content==='怎样比较两个物体？'){
            res.writeHead(200,{'Content-Type':'text/event-stream'});
            res.end('data: '+JSON.stringify({type:'response.completed',response:{output:[{type:'message',role:'assistant',content:[{type:'output_text',text:'收到追问。'}]}]}})+'\n\n');return;
        }
        if(request.input[0].content==='pan'){
            const text=Array.from({length:70},(_,i)=>'第 '+(i+1)+' 段　阅读视口内的拖动测试。').join('\n\n');
            res.writeHead(200,{'Content-Type':'text/event-stream'});
            res.end('data: '+JSON.stringify({type:'response.completed',response:{output:[{type:'message',role:'assistant',content:[{type:'output_text',text}]}]}})+'\n\n');return;
        }
        if(request.input[0].content==='queue'){
            const step=turn++;
            res.writeHead(200,{'Content-Type':'text/event-stream'});
            const event=e=>res.write('data: '+JSON.stringify(e)+'\n\n');
            const complete=text=>{event({type:'response.completed',response:{output:[{type:'message',role:'assistant',content:[{type:'output_text',text}]}]}});res.end()};
            if(step===0){event({type:'response.completed',response:{output:[{type:'function_call',name:'ask_user',arguments:JSON.stringify(scenarios.decision),call_id:'decision'}]}});res.end();return}
            event({type:'response.output_text.delta',delta:'正在处理第 '+step+' 个请求…'});
            if(step===1||step===2||step===5)return;
            if(step===6){event({type:'response.failed',response:{error:{code:'server_is_overloaded'}}});res.end();return}
            setTimeout(()=>complete('已完成第 '+step+' 个请求。'),400);
            return;
        }
        if(request.input[0].content==='recovery'){
            const output=text=>({type:'response.completed',response:{output:[{type:'message',role:'assistant',content:[{type:'output_text',text}]}]}});
            const response=[
                {type:'response.completed',response:{output:[{type:'function_call',name:'await_user_input',arguments:'{}',call_id:'input'}]}},
                output('下一步 {{text:why}}'),
                {type:'response.failed',response:{error:{code:'server_is_overloaded'}}},
                output('接着原来的问题继续。')
            ][turn++];
            res.writeHead(200,{'Content-Type':'text/event-stream'});
            res.end('data: '+JSON.stringify(response)+'\n\n');return
        }
        if(request.input[0].content==='live'){
            res.writeHead(200,{'Content-Type':'text/event-stream'});
            const event=e=>res.write('data: '+JSON.stringify(e)+'\r\n\r\n');
            const send=delta=>event({type:'response.output_text.delta',delta});
            const split=liveText.indexOf('=vt');
            send(liveText.slice(0,split));
            setTimeout(()=>send(liveText.slice(split)),750);
            const tick=setInterval(()=>{
                if(!existsSync(join(state,'live-end')))return;
                clearInterval(tick);
                event({type:'response.completed',response:{output:[{id:'answer',type:'message',role:'assistant',content:[{type:'output_text',text:liveText}]}]}});
                res.end();
            },100);
            res.on('close',()=>clearInterval(tick));
            return;
        }
        if(request.input[0].content==='checkpoint'){
            res.writeHead(200,{'Content-Type':'text/event-stream'});
            const send=delta=>res.write('data: '+JSON.stringify({type:'response.output_text.delta',delta})+'\n\n');
            send('断点之前的正文。');
            setTimeout(()=>send('后续片段也在。'),720);
            return;
        }
        if(request.input[0].content==='stream'){
            appendFileSync(join(state,'events.log'),Date.now()+' request-'+turn+'\n');
            const event=e=>res.write('data: '+JSON.stringify(e)+'\r\n\r\n');
            const delta=text=>event({type:'response.output_text.delta',delta:text});
            const complete=output=>{event({type:'response.completed',response:{output}});res.end()};
            const message=text=>({id:'answer',type:'message',role:'assistant',content:[{type:'output_text',text}]});
            const step=turn++;
            if(step===2||step===5){
                res.writeHead(step===2?503:401,{'Content-Type':'application/json'});
                res.end(JSON.stringify({error:{message:'Bearer NEVER_SHOW_ME'}}));return;
            }
            res.writeHead(200,{'Content-Type':'text/event-stream'});
            switch(step){
                case 0:complete([{type:'function_call',name:'ask_user',arguments:JSON.stringify(scenarios.decision),call_id:'once'}]);break;
                case 1:delta('断线前的临时片段');res.end();break;
                case 3:
                    delta('第一段已经到达。');
                    setTimeout(()=>{delta('第二段也到达了。');
                        event({type:'response.output_item.done',output_index:0,item:message('第一段已经到达。第二段也到达了。')});
                        complete([])},1600);break;
                case 4:
                    delta('中止前已收到的部分。');
                    res.on('close',()=>appendFileSync(join(state,'events.log'),Date.now()+' cancelled\n'));
                    break;
                case 6:complete([message('手动重试成功。')]);break;
                default:res.end();
            }
            return;
        }
        const {wait,answer}=scenarios[Math.min(turn,scenarios.length-1)];
        const decision=wait&&request.tools?.some(t=>t.name==='await_user_input');
        let item=decision?
            {type:'function_call',name:'await_user_input',arguments:'{}',call_id:'call-'+turn}:
            {type:'message',role:'assistant',content:[{type:'output_text',text:answer}]};
        if(request.input[0].content==='grade'){
            let text='2 + 2 = {{text:sum}}\n\n{{checkbox:odd:3 是奇数}}';
            if(turn===1){
                const lines=request.input.find(e=>e.content?.startsWith('可供判题的最近表单快照。')).content;
                const {turn:source,submission}=JSON.parse(lines.split('\n')[1]).forms[0];
                const fields={'text:sum':{result:'incorrect',comment:'试着把两对物品放在一起。'},'checkbox:odd':{result:'correct',comment:'3 是奇数。'}};
                text='请再检查第一题。\n\n\x60\x60\x60texeed-grade\n'+JSON.stringify({forms:[{turn:source,submission,fields}]})+'\n\x60\x60\x60';
            }else if(turn===2)text='我们继续讨论下一步。';
            item={type:'message',role:'assistant',content:[{type:'output_text',text}]};
            turn++;
        }else if(request.input[0].content==='models'){
            if(turn===0)item={type:'function_call',name:'await_user_input',arguments:'{}',call_id:'pick'};
            else item={type:'message',role:'assistant',content:[{type:'output_text',text:turn===1?'下一步 {{text:why}}':'已收到。'}]};
            turn++;
        }else if(request.input[0].content==='files'){
            const prev=request.input.filter(x=>x.type==='function_call_output').map(o=>JSON.parse(o.output));
            const call=(name,args)=>({type:'function_call',name,arguments:JSON.stringify(args),call_id:'attachment-'+turn});
            const reply=text=>({type:'message',role:'assistant',content:[{type:'output_text',text}]});
            const page={offset:0,limit:10};
            const read=handle=>call('read_attachment',{handle,offset:0,max_chars:1000});
            switch(turn++){
                case 0:case 5:item=call('list_attachments',page);break;
                case 1:item=read(prev[0].items[0].handle);break;
                case 2:item=call('list_attachment_directory',{...page,handle:prev[0].items[1].handle});break;
                case 3:item=read(prev[2].entries[0].handle);break;
                case 4:item=reply('已核对快照和文件夹。');break;
                case 6:item=read(prev[0].items[2].handle);break;
                default:item=reply('已收到单独的附件。');
            }
        }else if(request.input[0].content==='decide'){
            assert(request.tools.some(t=>t.name==='ask_user'));
            if(turn<3)item={type:'function_call',name:'ask_user',arguments:JSON.stringify(scenarios.decision),call_id:'ask-'+turn};
            else item={type:'message',role:'assistant',content:[{type:'output_text',text:'好的，按你的决定继续。'}]};
            turn++;
        }else if (!decision)turn++;
        res.writeHead(200,{'Content-Type':'text/event-stream'});
        res.end('data: '+JSON.stringify({type:'response.completed',response:{output:[item],usage:{input_tokens:60,output_tokens:7}}})+'\n\n');
    });
    server.listen(0,'127.0.0.1',()=>{
        const profile={Id:'fixture',Name:'本机测试',Kind:'magpie',BaseUrl:'http://127.0.0.1:'+server.address().port+'/v1',Model:'fixture'};
        writeFileSync(join(dir,'profiles.json'),JSON.stringify({Profiles:[profile],ActiveProfileId:profile.Id}));
    });
    setTimeout(()=>server.close(),120000).unref();
}else{
    const projects=join(dir,'projects');
    const db=new DatabaseSync(join(projects,readdirSync(projects).find(s=>s.endsWith('.db'))),{readOnly:true});
    const book=JSON.parse(db.prepare('SELECT value FROM catalog WHERE id=1').get().value);
    const row=db.prepare('SELECT body,digest FROM transcripts WHERE id=?').get(book.ActiveConversationId);
    assert.equal(row.digest,createHash('sha256').update(row.body).digest('hex').toUpperCase());
    const {Turns}=JSON.parse(row.body);
    const journal=['crash','journal'].includes(action)?db.prepare('SELECT * FROM gpui_stream').all():null;
    const header=book.Conversations.find(c=>c.Header.Id===book.ActiveConversationId).Header;
    if(action==='first-child'){
        assert.equal(book.ActiveConversationId,'h1');
        assert.equal(header.Title,'前问');
        assert.equal(header.ParentConversationId,'c1');
        console.log('Verified first link opened its original child.');
        db.close();process.exit(0);
    }
    if(action==='numbers'||action==='ownline'){
        assert.equal(Turns.length,1);
        assert.equal(header.Draft,'未发送');
        const expected=action==='ownline'?{
            'text:soft':'one','textarea:softmulti':'first\nsecond','text:hard':'three',
            'text:withbefore':'four','text:withafter':'five','text:withstrong':'six',
            'text:alone':'seven','text:shared':'eight'
        }:{'textarea:softmulti':Array.from({length:200},(_,n)=>'第 '+(n+1)+' 行').join('\n')+'X'+'资料'.repeat(20)};
        assert.deepEqual(Turns[0].texeedFormDraftV1,expected);
        console.log('Verified saved fields in '+action);
        db.close();process.exit(0);
    }
    if(action==='form-aliases'){
        assert.equal(Turns.length,1);
        assert.equal(header.Draft,'未发送');
        assert.deepEqual(Turns[0].texeedFormDraftV1,{'text:same':'single','textarea:same':'multi','radio:same':'a','checkbox:same':'true'});
        console.log('Verified repeated choices, independent types and unsent draft after reload.');
        db.close();process.exit(0);
    }
    if(action==='rich-form'){
        assert.equal(Turns.length,1);
        assert.equal(header.Draft,'未发送');
        assert.deepEqual(Turns[0].texeedFormDraftV1,{'text:result':'12','text:extra':'5','checkbox:detail':'true'});
        assert.ok(Turns[0].Answer.includes('**比较**')&&Turns[0].Answer.includes('$v_1 < v_2$'));
        console.log('Verified mixed table, question, checkbox, original markup and separate unsent draft.');
        db.close();process.exit(0);
    }
    if(action==='old-field'){
        const [q,reply]=Turns;
        assert.equal(header.Draft,'未发送');
        assert.deepEqual(reply.texeedFormSubmissionsV1[0].Values,{q:'旧答案'});
        assert.deepEqual(q.texeedFormDraftV1,{q:'旧答案','text:q':'42','checkbox:q':'true'});
        assert.equal(q.texeedFormManualReopenV1,reply.Id);
        db.close();console.log('Verified unresolved historical field, independent answers and old submission.');
        process.exit(0);
    }
    if(action==='wide-form'){
        const [q,reply]=Turns;
        const original=reply.texeedFormSubmissionsV1[0];
        assert.equal(q.texeedFormManualReopenV1,reply.Id);
        assert.equal(header.Draft,'未发送');
        assert.equal(original.Values['textarea:g'],'70');
        assert.deepEqual(q.texeedFormDraftV1,{...original.Values,'textarea:g':'707'});
        console.log('Verified final column edit, unchanged previous submission, other answers and draft.');
        db.close();process.exit(0);
    }
    if(action==='mention'||action==='mention-sent'){
        const file='@"notes folder/lesson.txt"',folder='@"notes folder/"';
        const tokens=entries=>entries.map(e=>e.__texeed_mention_token_v1);
        const draft='abc@lesson '+file+' '+folder+' @exer @lesson.md ';
        if(action==='mention'){
            assert.equal(header.Draft,draft);
            assert.deepEqual(tokens(header.Entries),[file,folder,'@lesson.md']);
            assert.equal(header.Entries[2].AttachmentSelection??header.Entries[2].Selected,false);
            assert.deepEqual(header.Entries.map(e=>e.Files[0].ReferenceKind),['file','directory','file']);
        }else{
            assert.equal(Turns.length,2);
            assert.equal(Turns[0].Question,draft.trim());
            assert.deepEqual(tokens(Turns[0].SentAnnotations),[file,folder]);
            assert.deepEqual(tokens(header.Entries),[undefined]);
            assert.equal(header.Entries[0].AttachmentSelection??header.Entries[0].Selected,false);
            const requests=readFileSync(log,'utf8').trim().split('\n').map(line=>JSON.parse(line));
            assert.equal(requests.length,2);
            const [first,later]=requests.map(r=>JSON.stringify(r.input));
            assert(first.includes('edited after selection') && first.includes('[已选目录首层]'));
            assert(!later.includes('edited after selection') && !later.includes('[本轮文件引用'));
            assert(!first.includes('# File') && !later.includes('# File'));
            assert.equal(Turns[1].Question,'follow up');
        }
        console.log('Verified '+action+' references and draft state.');
        process.exit(0);
    }
    if(action==='find'){
        assert.equal(book.ActiveConversationId,'c1');
        assert.deepEqual(Turns.slice(0,3).map(t=>t.Collapsed),[true,false,true]);
        assert.ok(Turns.slice(0,3).every(t=>!t.FoldGroup));
        assert.equal(header.Draft,'新草稿 1');
        assert.ok(Turns.every(t=>!t.Answer.includes('nomatch')));
        assert.equal(book.Conversations.find(c=>c.Header.Id==='c2').Header.Draft,'草稿 2');
        console.log('Verified target-only expansion, adjacent folds, input focus and both drafts.');
        process.exit(0);
    }
    if(action==='budget'){
        const all=readFileSync(log,'utf8').trim().split('\n').map(line=>JSON.parse(line));
        const summary=r=>r.instructions.startsWith('你是会话状态整理器');
        const notes=all.filter(summary),requests=all.filter(r=>!summary(r));
        if(Turns.length===5){
            assert.equal(Turns[0].Answer,'修订正文。'.repeat(350));
            assert.equal(Turns[4].Answer,'budget-edit 完成');
            assert.match(header.gpuiContextMemory.Summary,/修订摘要1/);
            const input=JSON.stringify(requests.at(-1).input);
            assert.match(input,/修订摘要1/);assert.doesNotMatch(input,/历史资料1|原始正文/);
            assert.match(input,/保留草稿budget-edit/);
            assert.equal(header.Draft,'');
            console.log('Verified renewed history summary after a source correction.');process.exit(0)
        }
        for(const r of notes){
            assert(!r.tools);assert.equal(r.reasoning.effort,'low');
            assert.equal(r.input.length,1);assert.equal(r.input[0].role,'user');
            const content=r.input[0].content;
            assert.doesNotMatch(content,content.startsWith('历史轮次')?/budget-two|budget-third|budget-work/:/budget-work/);
        }
        assert.equal(Turns[0].Answer,'原始正文。'.repeat(350));
        assert.equal(Turns[1].Answer,'budget-two 完成');
        const stateSummary=header.gpuiContextMemory;
        assert.equal(stateSummary.Summary,'历史资料1\n\n历史资料2');
        assert.deepEqual(stateSummary.TurnIds,[Turns[0].Id]);
        assert.equal(notes.filter(r=>r.input[0].content.startsWith('历史轮次')).length,2);
        for(const req of requests.slice(1)){
            assert(!JSON.stringify(req.input).includes('原始正文'));
            if(!JSON.stringify(req.input).includes('[此前工作'))assert(JSON.stringify(req.input).includes('历史资料1'));
        }
        if(Turns.length>2){
            assert.equal(Turns.length,4);
            assert.equal(Turns[2].Answer,'budget-third 完成');
            assert.equal(Turns[3].Answer,'budget-work 完成');
            assert.equal(requests.length,5);
            const work=notes.filter(r=>r.input[0].content.startsWith('此前工作，'));
            assert.ok(work.length>=2);assert.match(work.map(r=>r.input[0].content).join(''),/读入样本/);
            const last=requests.at(-1).input;
            assert.match(last[0].content,/此前工作状态摘要/);
            assert.ok(JSON.stringify(last.at(-1)).includes('budget-work'));
            assert.equal(header.Draft,'保留草稿')
        }else assert.equal(requests.length,2);
        console.log('Verified summary boundaries, ordered chunks and complete transcript.',Turns.length);process.exit(0);
    }
    if(action.startsWith('proof-')){
        const requests=readFileSync(log,'utf8').trim().split('\n').map(line=>JSON.parse(line));
        const probe=action.slice(6);
        assert.equal(requests.length,probe==='limit'?6:probe==='tool'?2:3);
        assert(requests[0].tools.some(t=>t.name==='create_source'));
        for(const r of requests.slice(1)){
            assert(!r.tools);
            assert.match(r.instructions,/当前仅校对上一份回答/);
            assert.match(r.input.at(-1).content,/数学排版检查未通过/);
            assert.equal(r.input.at(-2).role,'assistant');
        }
        assert.match(requests[1].input.at(-1).content,/编译诊断/);
        assert.equal(Turns.length,1);
        const turn=Turns[0];
        const diagnostics=turn.Segments.filter(s=>s.Kind==='activity'&&s.Text.includes('原稿与诊断'));
        assert.equal(diagnostics.length,probe==='limit'?6:probe==='tool'?1:2);
        assert.match(diagnostics[0].Details,/\\frac\{a\}\{b\$\$/);
        assert.equal(header.Draft,'下一问');
        if(probe==='repair'){
            assert.match(requests[2].input.at(-1).content,/至少 2 个不同公式/);
            assert.equal(turn.EndReason,null);
            assert.equal(turn.Segments.filter(t=>t.Kind==='final').length,1);
            assert.deepEqual(turn.Segments.filter(t=>t.Id.startsWith('math-proofread-')).map(t=>t.Text),['公式排版检查通过 · 2 个不同公式']);
            assert.match(turn.Answer,/\\frac\{a\}\{b\}\$\$/);
        }else{
            assert.equal(turn.EndReason,'program');
            assert.equal(turn.Incomplete,true);
            assert(turn.Segments.some(t=>t.Text==='公式校对未完成'));
            assert(!turn.Answer);
        }
        console.log('Verified formula checks, diagnostics, restricted correction and saved response.',probe);process.exit(0)
    }
    if(action==='project-stop'){
        assert.equal(Turns[0].EndReason,'user');
        assert.equal(readFileSync(log,'utf8').trim().split('\n').length,1);
        assert(!readdirSync(join(state,'project')).includes('late.txt'));
        assert.equal(readFileSync(join(state,'project','note.md'),'utf8'),'# 第一个例子未保存恢复');
        console.log('Verified running command stopped and Markdown editing resumed.'); process.exit(0)
    }
    if(action==='project-consent'){
        const last=JSON.parse(readFileSync(log,'utf8').trim().split('\n').at(-1));
        const results=last.input.filter(t=>t.type==='function_call_output').map(t=>t.output);
        assert.equal(header.Permission,1);assert.equal(header.Draft,'下一问');
        assert.equal(results.length,5);assert.match(results[0],/拒绝/);
        for(const k of [1,2,3])assert.match(results[k],/退出码：0.*重新加载/s);
        assert.match(results[4],/用户意见：先说明/);
        assert.match(readFileSync(join(state,'project','note.md'),'utf8'),/已更新/);
        console.log('Verified denial, once, exact grant, reuse, feedback and refresh.');process.exit(0)
    }
    if(action.startsWith('project-')){
        const requests=readFileSync(log,'utf8').trim().split('\n').map(line=>JSON.parse(line));
        assert.equal(requests.length,14);
        const records=Turns[0].Segments.filter(s=>s.Kind==='activity');
        assert.equal(records.length,14);
        assert.equal(records[0].Details,requests[0].input[0].content.slice(inventoryPrefix.length));
        assert(!records.some(s=>s.Details==='等待执行结果…'));
        const results=requests.at(-1).input.filter(m=>m.type==='function_call_output').map(m=>m.output);
        const tex=action==='project-tex';
        assert.equal(Turns[0].Answer,'已完成本轮检查。');
        assert.equal(header.Draft,'下一问');
        assert.match(results[0],/notes\/README/);assert.doesNotMatch(results[0],/hidden/);
        assert.match(results[1],/notes\/README:1: private example/);
        assert.match(results[2],tex?/First paragraph/:action==='project-readonly'?/第一个例子/:/第一个例子未保存/);
        assert.match(results[3],/相对路径/);assert.match(results[4],/只读构建配置|1: \{\}/);
        if(action==='project-readonly'){
            assert.equal(header.Permission,2);
            for(const r of requests)assert(!r.tools.some(t=>['replace_source','create_source','save_project','compile_project','shell'].includes(t.name)));
            for(const i of [5,6,7,9,10,11,12])assert.match(results[i],/只读/);
            assert.match(results[8],/第一个例子/);
            assert(!readdirSync(join(state,'project','notes')).includes('check.tex'));
            assert.equal(readFileSync(join(state,'project','note.md'),'utf8'),'# 第一个例子');
            console.log('Verified read-only mode against unsolicited write tools.');process.exit(0)
        }
        assert.match(results[5],/首次修改/);
        for(const idx of [6,7])assert.match(results[idx],/已修改/);
        const prev=tex?'First paragraph':'第一个例子未保存',next=tex?'Checked paragraph':'第三个例子未保存';
        assert(results[8].includes(next));assert.match(results[9],/已保存/);
        assert.match(results[10],/已创建/);assert.match(results[11],/已有同名|不覆盖/);
        assert.match(results[12],tex?/编译成功.*check\.tex.*默认入口 main\.tex/:/没有 TeX 主文件/);
        const dir=join(state,'ai','backups'),backups=readdirSync(dir);
        assert.equal(backups.length,1);
        const folder=join(dir,backups[0]),backup=readdirSync(folder).find(s=>!s.endsWith('.json'));
        assert(readFileSync(join(folder,backup),'utf8').includes(prev));
        assert(readFileSync(join(state,'project',tex?'main.tex':'note.md'),'utf8').includes(next));
        assert(readFileSync(join(state,'project','notes','check.tex'),'utf8').includes('Independent entry'));
        console.log('Verified live reads, boundaries, backup, replacements, writes and compile target.',action);
        process.exit(0)
    }
    if(action==='photo'){
        assert.equal(Turns.length,2);
        const sent=Turns.at(-1);
        assert.equal(sent.Prompt,'');
        assert.equal(sent.SentAnnotations.length,1);
        const image=sent.SentAnnotations[0].Images[0].ImageBase64;
        assert(image.startsWith('iVBOR'));
        const request=withoutSource(JSON.parse(readFileSync(log,'utf8').trim()));
        const parts=request.input.filter(v=>v.role==='user').at(-1).content;
        assert.equal(parts.length,2);
        assert.deepEqual(parts[1],{type:'input_image',image_url:'data:image/png;base64,'+image});
        assert.equal(header.Draft,'');
        assert.equal(header.Entries.length,0);
        assert.equal(sent.Answer,'收到追问。');
        console.log('Verified image-only request against the saved bytes');
        process.exit(0);
    }
    if(action==='paste'||action==='paste-send'){
        const sent=action==='paste-send';
        const entries=sent?Turns.at(-1).SentAnnotations:header.Entries;
        assert.equal(entries.length,3);
        const [ref,photo,paths]=entries;
        assert.equal(ref.AnswerAnchor.Quote,'第二次出现');
        assert.equal(ref.Question,sent?'请看图补充':'请看图');
        assert.equal(ref.Images.length,sent?2:1);
        assert.equal(photo.EntryKind,'attachment');
        assert.equal(photo.Images.length,1);
        assert.notEqual(ref.Images[0].ImageBase64,photo.Images[0].ImageBase64);
        assert.equal(paths.Files[0].Name,'exercise.md');
        assert(paths.Files[0].BlobId);
        assert.equal(paths.Files[1].ReferenceKind,'directory');
        assert.match(paths.Files[1].ReferencePath,/resources\\$/);
        if(sent){
            const request=JSON.parse(readFileSync(log,'utf8').trim());
            const parts=request.input.filter(v=>v.role==='user').at(-1).content;
            const directory=parts.pop();
            assert.equal(directory.type,'input_text');
            assert.match(directory.text,/^\[已选目录首层\] /);
            const listing=JSON.parse(directory.text.slice('[已选目录首层] '.length));
            assert.match(listing.handle,/^attachment_[a-f0-9]{64}$/);
            assert.equal(listing.listing_complete,true);
            assert.deepEqual(listing.entries,[]);
            assert.equal(parts.at(-1).text,filePrefix+'"exercise.md"');
            const r=withoutSource(request);
            const input=r.input.filter(v=>v.role==='user').at(-1).content;
            assert.match(input[0].text,/未发送/);
            assert.match(input[0].text,/请看图补充/);
            assert.deepEqual(input.slice(1).map(v=>v.image_url),[ref,photo].flatMap(e=>e.Images.map(image=>'data:image/png;base64,'+image.ImageBase64)));
            assert(!header.Entries.length);
            assert.equal(Turns.length,2);
            assert.equal(Turns[1].Answer,'收到追问。');
        }else assert.equal(header.Draft,'未发送');
        console.log('Verified pasted note, image and paths',action);
        process.exit(0)
    }
    if(action.startsWith('rewrite-')){
        const probe=action.slice(8);
        const requests=readFileSync(log,'utf8').trim().split('\n').map(l=>withoutSource(JSON.parse(l)));
        const unbound=['discuss','readonly','stale'].includes(probe);
        const writable=!unbound&&probe!=='deny';
        const result=i=>requests[i].input.filter(t=>t.type==='function_call_output').at(-1)?.output;
        assert.equal(requests[0].tools.some(t=>t.name==='apply_answer_revision'),!unbound);
        assert.equal(Turns.length,3);
        const [t,other,cmd]=Turns;
        assert(!cmd.Incomplete);assert(!cmd.RevisionHistory);assert(!header.Draft);
        if(unbound)assert.match(result(1),/未授权/);
        else{
            assert.equal(cmd.RevisionRequest.TargetTurnId,t.Id);
            const offset=probe==='clarify'?2:0;
            const page=JSON.parse(result(offset+1));
            assert.equal(page.target,'t1');
            if(probe==='annotation'){
                assert.equal(page.task_history[0].annotations[0].instruction,'请改写这一段');
                assert.equal(page.rows[0].parts[1].kind,'keep');
            }else assert.match(page.task_history[0].instruction,/改写第1轮/);
            if(probe==='manual')assert.equal(page.rows[0].parts[0].value,'已修改的手动稿。');
            if(probe==='clarify'){
                assert.equal(cmd.InputReplies.length,1);
                assert.match(JSON.stringify(page.task_history[0].replies),/采用第二版/);
                assert.equal(cmd.RevisionRequest.AwaitingReply,false);
            }
            if(writable){
                assert.match(result(offset+2),/已保存到第 1 轮/);
                assert.match(result(offset+2),/"target":"t2"/);
                assert.deepEqual(t.RevisionHistory.map(h=>h.Author),probe==='manual'?['ai','user','ai']:['ai','ai']);
                assert(t.RevisionHistory.at(-1).OperationId.startsWith(cmd.RevisionRequest.TaskId+'/'));
                assert.equal(t.RevisionHistory[0].Sources['t1-answer'],'匀速的例子。');
            }else assert.match(result(2),/拒绝/);
        }
        assert.equal(t.Answer,writable?'小车沿直线匀速向东。':'匀速的例子。');
        assert.equal(other.Answer,probe==='related'?'第 1 轮的小车。':'第 1 轮的例子。');
        if(!writable)assert(!t.RevisionHistory);
        console.log('Verified revision request',probe);
        process.exit(0)
    }
    if(action.startsWith('revision-')){
        const t=Turns[0];
        const source='# 匀速运动\n\n导语。先检查前提。\n\n## 速度\n\n两次出现。第二次出现。再次核对。\n\n说明与例子。';
        const updated=source.replace('第二次','第二正确\n\n再次次');
        assert.equal(Turns.length,1);
        assert.equal(header.Draft,action==='revision-review'?'请改写第 1 轮：未发送':'未发送');
        assert.equal(t.Segments[0].Text,t.Answer);
        if(action==='revision-empty'){
            const final=source.replace('速度\n\n两次出现。第二次出现。再次核对。','速度甲');
            assert.equal(t.Answer,final,JSON.stringify(t.UserRevisionDraft?.Rows));
            assert.deepEqual(t.RevisionHistory.map(h=>h.Sources.s1),[source,final]);
            const rows=t.RevisionHistory.at(-1).Rows;
            assert.equal(rows[2].Level,2);
            assert.equal(rows[2].Text,'速度甲');
            assert.deepEqual(rows.flatMap(r=>r.Links.map(l=>[r.Id,l.Id,l.Offset])),[[rows[2].Id,'h1',3],[rows[2].Id,'h2',3]]);
            assert.ok(!t.UserRevisionDraft);
        }else if(action==='revision-objects'){
            const before=source.replace('再次核对。','请看 \\eqref{a} 和 \\ref{b} 还有 `code`。');
            const kept=source.replace('两次出现。第二次出现。再次核对。','保留\\eqref{a}甲\\ref{b}`code`');
            assert.equal(t.Answer,kept,JSON.stringify(t.UserRevisionDraft?.Rows?.map(r=>r.Text)));
            assert.deepEqual(t.RevisionHistory.map(h=>h.Author),['ai','user']);
            assert.deepEqual(t.RevisionHistory.map(h=>h.Sources.s1),[before,kept]);
            assert.ok(!t.UserRevisionDraft);
        }else if(action==='revision-arrows'){
            const kept=source.replace('## 速度','## 速度大小');
            assert.equal(t.Answer,kept);
            assert.deepEqual(t.RevisionHistory.map(h=>h.Author),['ai','user']);
            assert.deepEqual(t.RevisionHistory.map(h=>h.Sources.s1),[source,kept]);
            assert.ok(!t.UserRevisionDraft);
        }else if(action==='revision-rows'){
            const kept=source.replace('导语。先检查前提。\n\n## 速度\n\n','');
            assert.equal(t.Answer,kept);
            assert.deepEqual(t.RevisionHistory.map(h=>h.Author),['ai','user']);
            assert.deepEqual(t.RevisionHistory.map(h=>h.Sources.s1),[source,kept]);
            assert.ok(!t.UserRevisionDraft);
        }else if(action==='revision-repair'){
            const req=withoutSource(JSON.parse(readFileSync(log,'utf8').trim()));
            assert.equal(req.text.format.name,'texeed_inline_math_repair');
            assert(!req.tools);assert.equal(req.input.length,1);
            const issues=JSON.parse(req.input[0].content);
            assert.equal(issues.length,1);assert.equal(issues[0].tex,'\\bogus{a}');
            assert(!JSON.stringify(req).includes('匀速运动'));
            assert(!JSON.stringify(req).includes('未发送'));
            assert.equal(t.Answer,source.replace('第二次','第二正确 $a^2$ 次'));
            assert.deepEqual(t.RevisionHistory.map(h=>h.Author),['ai','user']);
            assert(!t.UserRevisionDraft);
        }else if(action==='revision-invalid'){
            assert.equal(t.Answer,source);
            assert.equal(t.UserRevisionDraft.Rows[3].Text,'两次出现。第二正确 $\\bogus{a}$ 次出现。再次核对。');
            assert.ok(!t.RevisionHistory);
        }else if(action==='revision-draft'||action==='revision-currency'){
            assert.equal(t.Answer,source);
            assert.deepEqual(t.UserRevisionDraft.Rows.map(r=>r.Text),['匀速运动','导语。先检查前提。','速度',action==='revision-currency'?'两次出现。第二正确$x$':'两次出现。第二正确','再次次出现。再次核对。','说明与例子。']);
            assert.ok(!t.RevisionHistory);
        }else{
            assert.equal(t.Answer,updated);
            assert.ok(!t.UserRevisionDraft);
            assert.deepEqual(t.RevisionHistory.map(h=>h.Author),['ai','user']);
            assert.deepEqual(t.RevisionHistory.map(h=>h.Sources.s1),[source,updated]);
            assert.equal(t.RevisionHistory[0].Id,'original');
            assert.equal(t.RevisionHistory[1].Rows.length,6);
            assert.equal(new Set(t.RevisionHistory[1].Rows.map(r=>r.Id)).size,6);
        }
        assert.equal(readdirSync(state).includes('sent.jsonl'),action==='revision-repair');
        console.log('Verified revision',action);
        db.close();
        process.exit(0);
    }
    if(action.startsWith('doc-')){
        const probe=action.slice(4);
        const [turn]=Turns;
        assert.equal(Turns.length,1);
        assert.equal(turn.Segments.at(-1).Text,'收到追问。');
        assert.equal(header.Draft,'');
        if(probe)assert.deepEqual(header.Entries,[]);
        else{
            assert.equal(header.Entries.length,1);
            assert.equal(header.Entries[0].ReferenceSelection,false);
            assert.equal(header.Entries[0].Sources[0].Text,'| 项目 | 速度 |\n| --- | --- |\n| 甲 | 每秒三米 |');
        }
        const {input}=withoutSource(JSON.parse(readFileSync(log,'utf8').trim()));
        assert.equal(input.length,1);
        const entries=turn.SentAnnotations;
        const content=input[0].content;
        if(probe==='pdf'){
            assert.equal(entries.length,2);
            assert.deepEqual(entries.map(e=>e.Question),['红字复核','']);
            assert.equal(entries[0].PdfRevision,entries[1].PdfRevision);
            assert.match(entries[0].PdfRevision,/^[0-9A-F]{64}$/);
            assert.equal(entries[0].gpuiMainFile,'main.tex');
            assert.deepEqual(entries.map(e=>e.PdfBlocks.map(b=>b.Page)),[[1],[1,2]]);
            assert.equal(content.length,4);
            assert.equal(content[0].type,'input_text');
            assert.match(content[0].text,/红字.*页码.*页码.*页码/s);
            assert.doesNotMatch(content[0].text,/ImageBase64|data:image/);
            entries.flatMap(e=>e.PdfBlocks).forEach((b,k)=>{
                assert.equal(content[k+1].type,'input_image');
                assert.equal(content[k+1].image_url,'data:image/png;base64,'+b.ImageBase64);
                const png=Buffer.from(b.ImageBase64,'base64');
                assert.equal(png.subarray(1,4).toString(),'PNG');
                assert.ok(Math.abs(png.readUInt32BE(16)-b.Width*2)<2.1);
                assert.ok(Math.abs(png.readUInt32BE(20)-b.Height*2)<2.1);
                assert.ok(Math.abs(b.X-b.gpuiView[0])<.01);
                assert.ok(Math.abs(b.Y+b.gpuiView[3]-792)<.01);
            });
        }else{
            const file=probe==='tex'?'main.tex':'圈选.md';
            const src=readFileSync(join(state,'..','project',file),'utf8').replaceAll('\r\n','\n');
            const blocks=entries.flatMap(e=>e.Sources);
            assert.deepEqual(blocks.map(b=>b.Text),probe==='tex'?['乙丙丁，原文']:['甲乙丙丁','每秒三米','\\alpha+\\beta']);
            assert.equal(entries[0].Question,probe?(JSON.parse(readFileSync(join(state,'settings.json'),'utf8')).ReplaceCurrencySymbols?'请查错$x$':'请查错'):'请查错原文');
            const sent=content.split('\n').filter(s=>s.startsWith('{')).map(s=>JSON.parse(s));
            assert.deepEqual(sent.map(s=>s.批注),entries.map(e=>e.Question));
            assert.deepEqual(sent.flatMap(s=>s.选区),blocks);
            for(const b of blocks){
                assert.equal(b.File,file);
                assert.equal(src.slice(b.Offset,b.Offset+b.Text.length),b.Text);
                assert.equal(b.Revision,createHash('sha256').update(src).digest('hex').toUpperCase());
                assert.equal(b.StartLine,src.slice(0,b.Offset).split('\n').length);
                assert.equal(b.EndLine,b.StartLine+b.Text.split('\n').length-1);
            }
        }
        console.log('Verified selected document blocks in SQLite and actual request.',probe);
        db.close();
        process.exit(0);
    }
    if(['notes','edited-note','posted-note'].includes(action)){
        const sent=action==='posted-note',initial=action==='notes';
        assert.equal(header.Draft,sent?'':'未发送');
        assert.equal(Turns.length,sent?2:1);
        const entries=sent?Turns[1].SentAnnotations:header.Entries;
        assert.equal(entries.length,1);
        const [e]=entries;
        assert.equal(e.Question,initial?'请解释这里':'仅批注');
        const quote=initial?'第二次出现':'导语。先检查前提。';
        assert.equal(e.AnswerAnchor.Quote,quote);
        assert.equal(e.AnswerAnchor.TextOffset,Turns[0].Answer.indexOf(quote));
        assert.equal(e.AnswerAnchor.CapturedRevisionId,'original');
        assert.equal(e.__texeed_session_excerpt_v1.SourceConversationId,'c1');
        if(sent){
            assert.deepEqual(header.Entries,[]);
            const request=withoutSource(JSON.parse(readFileSync(log,'utf8').trim()));
            assert.equal(request.input.length,3);
            assert.equal(request.input[1].content,Turns[0].Answer);
            const prompt=request.input[2].content;
            assert.match(prompt,/^未发送.*导语。先检查前提。.*仅批注/s);
            assert.doesNotMatch(prompt,/第二次出现|请解释这里/);
            assert.equal(Turns[1].Segments.at(-1).Text,'收到追问。');
        }else assert.ok(!readdirSync(state).includes('sent.jsonl'));
        console.log('Verified '+action+', ownership, quote and draft.');
        db.close();
        process.exit(0);
    }
    if(action==='targets'){
        const headers=book.Conversations.map(c=>c.Header);
        assert.deepEqual(headers.map(c=>c.Draft),['未发送','草稿1','草稿2','草稿3']);
        assert.deepEqual(headers.map(c=>c.Entries?.length??0),[0,1,0,0]);
        assert.equal(book.ActiveConversationId,'c2');
        const e=header.Entries[0];
        assert.equal(e.__texeed_session_excerpt_v1.SourceConversationId,'c1');
        assert.equal(e.Question,'保留给乙');
        assert.equal(e.AnswerAnchor.Quote,'导语。先检查前提。');
        assert.ok(!readdirSync(state).includes('sent.jsonl'));
        console.log('Verified four similar titles, frozen target and independent drafts.');
        db.close();
        process.exit(0);
    }
    if(action==='branch'){
        const [parent,child]=book.Conversations.map(c=>c.Header);
        assert.equal(book.ActiveConversationId,parent.Id);
        assert.equal(parent.Draft,'未发送');
        assert.equal(child.Title,'第二次出现');
        assert.equal(child.ParentConversationId,parent.Id);
        assert.equal(child.SelectedModelId,'fixture');
        assert.equal(child.SelectedReasoningEffort,'high');
        assert.equal(child.BranchAnchor.CapturedRevisionId,'original');
        assert.equal(child.BranchAnchor.Quote,'第二次出现');
        assert.equal(child.BranchAnchor.Offset,Turns[0].Answer.indexOf('第二次出现'));
        assert.deepEqual(child.Entries,[]);
        assert.equal(child.Draft,'');
        const branch=JSON.parse(db.prepare('SELECT body FROM transcripts WHERE id=?').get(child.Id).body);
        assert.deepEqual(branch.InheritedTurns.map(t=>t.Id),['t0','t1']);
        assert.equal(branch.InheritedTurns[1].UserRevisionDraft,undefined);
        assert.equal(Turns[0].UserRevisionDraft.Text,'未完成的整理');
        assert.equal(branch.Turns.length,1);
        const [turn]=branch.Turns;
        assert.equal(turn.Question,'请解释');
        assert.equal(turn.Segments.at(-1).Text,'收到追问。');
        assert.equal(turn.SentAnnotations.length,1);
        const [entry]=turn.SentAnnotations;
        assert.equal(entry.__texeed_branch_origin_lock_v1,true);
        assert.equal(entry.__texeed_session_excerpt_v1.SourceConversationId,parent.Id);
        assert.deepEqual(entry.AnswerAnchor,child.BranchAnchor);
        const request=withoutSource(JSON.parse(readFileSync(log,'utf8').trim()));
        assert.equal(request.model,'fixture');
        assert.equal(request.reasoning.effort,'high');
        assert.equal(request.input.length,5);
        assert.deepEqual(request.input.map(x=>x.role),['user','assistant','user','assistant','user']);
        assert.deepEqual(request.input.slice(0,4).map(x=>x.content),['祖先问题','祖先回答',Turns[0].Question,Turns[0].Answer]);
        assert.match(request.input[4].content,/请解释.*第二次出现/s);
        assert.doesNotMatch(JSON.stringify(request.input),/未完成的整理|后续不继承|未发送/);
        console.log('Verified frozen branch prefix, model, source, sent reference and parent draft.');
        db.close();
        process.exit(0);
    }
    if(action==='picture-anchor'){
        const raw='![轨道示意图](orbit%20plot.svg)',source=Turns[0].Answer;
        assert.equal(header.Draft,'未发送');
        assert.equal(header.Bookmarks.length,1);
        assert.equal(header.Entries.length,1);
        assert.equal(header.Entries[0].Question,'轨道');
        const label='[图片] 轨道示意图';
        assert.equal(header.Bookmarks[0].Label,label);
        for(const a of [header.Bookmarks[0].Anchor,header.Entries[0].AnswerAnchor]){
            assert.equal(a.Quote,label);
            assert.equal(a.gpuiSource,raw);
            assert.equal(a.TextOffset,source.indexOf(raw));
            assert.equal(a.Length,raw.length);
        }
        console.log('Verified image bookmark, annotation, draft and source offsets.');
        db.close();
        process.exit(0);
    }
    if(action==='marks'||action==='deleted'){
        const first=Turns[0].Segments[0];
        assert.equal(header.Draft,'未发送');
        assert.ok(Math.abs(header.BookmarkBallX-.8295)<.004 && Math.abs(header.BookmarkBallY-.2161)<.004);
        if(action==='deleted'){
            assert.deepEqual(header.Bookmarks,[]);
            assert.equal(header.BookmarkSort,'alphabetical');
        }else{
            assert.equal(header.Bookmarks.length,1);
            const [{Label,Anchor:a,FoldKeys}]=header.Bookmarks;
            assert.equal(Label,'乙段');
            assert.equal(a.Quote,'第二次出现');
            assert.equal(a.gpuiSource,a.Quote);
            assert.equal(a.TurnId,'t1');
            assert.equal(a.SegmentId,first.Id);
            assert.equal(a.TextOffset,first.Text.indexOf(a.Quote));
            assert.equal(a.Length,a.Quote.length);
            assert.equal(a.Revision,createHash('sha256').update(first.Text).digest('hex').toUpperCase());
            assert.deepEqual(FoldKeys,['s1:0','s1:'+first.Text.indexOf('## 速度')]);
            assert.ok(FoldKeys.every(k=>!Turns[0].CollapsedSections?.[k]));
        }
        console.log('Verified '+action+', position and draft.');
        db.close();
        process.exit(0);
    }
    if(action==='sections'){
        const [turn]=Turns;
        const [first]=turn.Segments;
        const key=first.Id+':'+first.Text.indexOf('## 检查条件');
        assert.equal(turn.CollapsedSections[key],true);
        assert.equal(turn.CollapsedSections[first.Id+':0'],false);
        assert.equal(turn.texeedFormDraftV1['text:box'],'42');
        assert.equal(header.Draft,'未发送');
        console.log('Verified UTF-16 heading offset, nested fold, field and draft.');
        db.close();
        process.exit(0);
    }else if(action==='history'){
        assert.equal(book.ActiveConversationId,'c14');
        assert.equal(header.Title,'Edited');
        assert.equal(header.Draft,'draft 14');
        assert.equal(Turns[0].Answer,'The needle lives here');
        const keep=Array.from({length:25},(_,idx)=>idx+1).filter(i=>i===14||!String(i).startsWith('1')).map(i=>'c'+i);
        const names=book.Conversations.map(r=>r.Header.Id);
        assert.deepEqual(names,keep);
        const ids=db.prepare('SELECT id FROM transcripts').all().map(r=>r.id);
        assert.deepEqual(ids.sort(),keep.sort());
        console.log('Verified 10 selected deletions, 15 retained transcripts, active title and draft.');
        db.close();
        process.exit(0);
    }
    db.close();
    const requests=readFileSync(log,'utf8').trim().split('\n').map(line=>withoutSource(JSON.parse(line)));
    if(action==='grade'){
        assert.equal(requests.length,3);
        assert.match(requests[1].instructions,/texeed-grade/);
        assert.equal(Turns.length,3);
        const [source,graded,ordinary]=Turns;
        const state=source.texeedFormGradingV1;
        const {Records:[record]}=state;
        assert.equal(state.Records.length,1);
        assert.equal(record.ReplyId,graded.Id);assert.equal(record.SubmissionId,graded.Id);
        assert.equal(graded.texeedFormGradingAppliedV1,createHash('sha256').update(graded.Answer).digest('hex').toUpperCase());
        assert.deepEqual(record.Values,{'checkbox:odd':'true','text:sum':'5'});
        assert.deepEqual(graded.texeedFormSubmissionsV1[0].Values,record.Values);
        assert.equal(record.Fields['checkbox:odd'].Result,'correct');
        assert.equal(record.Fields['text:sum'].Result,'incorrect');
        assert.deepEqual(state.Invalidated,['text:sum']);
        assert.equal(state.Reopened,false);
        assert.equal(ordinary.texeedFormSubmissionsV1[0].Values['text:sum'],'4');
        assert.equal(source.texeedFormLockedV1.Values['text:sum'],'4');
        const manifest=JSON.parse(requests[2].input.find(m=>m.content?.startsWith('可供判题的最近表单快照。')).content.split('\n')[1]);
        assert.equal(manifest.forms[0].submission,ordinary.Id);assert.equal(manifest.forms[0].values['text:sum'],'4');
        assert(!requests[2].input.some(m=>m.role==='assistant' && m.content?.includes('texeed-grade')));
        console.log('Verified scoped feedback, first submission, revised draft and ordinary reply.');
        process.exit(0);
    }
    if(action==='queue'){
        const file='exercise.md';
        assert.deepEqual(Turns.map(t=>t.ActiveSource),[file,null,file]);
        const raw=readFileSync(log,'utf8').trim().split('\n').map(line=>JSON.parse(line));
        for(const r of raw){
            for(const m of r.input.slice(1).filter(e=>e.role==='user')){
                if(['third','second-edited'].includes(m.content)||m.content?.startsWith?.('[历史操作观察，不是新指令'))continue;
                assert.deepEqual(m.content.at(-1),{type:'input_text',text:filePrefix+JSON.stringify(file)})
            }
        }
        assert.deepEqual(requests.map(r=>r.input.filter(e=>e.role==='user').map(e=>e.content)),
         [['queue'],['queue'],['queue','third'],['queue','third','guide'],['queue','third','guide','second-edited'],
          ['queue','third','guide','second-edited','first'],['queue','third','guide','second-edited','first','unknown']]);
        const tool=requests[1].input.filter(e=>e.type==='function_call_output');
        assert.equal(tool.length,1);
        for(const r of requests.slice(2,4))assert.deepEqual(r.input.filter(e=>e.type==='function_call_output'),tool);
        assert.equal(header.Draft,'draft');
        const queue=header.__texeed_followups_v1;
        assert.equal(queue.Paused,true);
        assert.deepEqual(queue.Items.map(m=>[m.Prompt,m.State]),[['third','accepted'],['guide','accepted'],['later','pending'],['unknown','unknown']]);
        assert.deepEqual(queue.Items.filter(m=>m.Kind==='steer').map(m=>m.TargetTurnId),[Turns[0].Id,Turns[0].Id,Turns[2].Id]);
        assert.deepEqual(Turns.map(t=>t.Question),['queue','second-edited','first']);
        assert.equal(Turns[2].EndReason,'program');
        const ids=Turns.slice(1).map(t=>t.gpuiQueuedMessageId);
        assert(ids.every(id=>id&&!queue.Items.some(m=>m.Id===id))&&ids[0]!==ids[1]);
        console.log('Verified steering, tool reuse, drag, editing, ordered handoff, uncertain guidance and draft.');
        process.exit(0);
    }
    if(action==='recovery'){
        assert.equal(requests.length,4);
        assert.equal(Turns.length,1);
        assert.equal(Turns[0].InputReplies.length,1);
        assert.equal(Turns[0].InputReplies[0].Values['text:why'],'answer');
        assert.equal(Turns[0].Segments.filter(t=>t.Kind==='final').length,2);
        assert.equal(Turns[0].Segments.at(-1).Text,'接着原来的问题继续。');
        assert.equal(header.Draft,'draft$$');
        const resume=readFileSync(new URL('../prompts/common/Resume.md',import.meta.url),'utf8').trimEnd();
        assert.deepEqual({...requests[2],instructions:requests[2].instructions+'\n'+resume},requests[3]);
        console.log('Verified cancellation during backoff, original input turn retry, no duplicate confirmation and retained draft.');
        process.exit(0);
    }
    if(action==='live'){
        assert.equal(requests.length,1);
        assert.equal(Turns.length,1);
        assert.equal(Turns[0].Answer,liveText);
        assert.equal(Turns[0].Segments.filter(r=>r.Kind==='final').length,1);
        assert.equal(Turns[0].gpuiInterruptedText,undefined);
        assert.equal(Turns[0].gpuiResponseId,undefined);
        console.log('Verified streamed final answer and single committed segment.');
        process.exit(0);
    }
    if(action==='crash'||action==='journal'){
        assert.equal(requests.length,1);
        assert.equal(Turns.length,1);
        const t=Turns[0], saved=journal;
        assert.equal(t.Question,'checkpoint');
        assert.equal(t.Answer,'');
        assert.equal(header.Draft,'unsent');
        const body='断点之前的正文。后续片段也在。';
        if(action==='journal'){
            assert.deepEqual(saved.map(s=>[s.id,s.turn,s.response,s.body]),[[header.Id,t.Id,t.gpuiResponseId,body]]);
            assert.equal(t.gpuiInterruptedText,undefined);
        }else{
            assert.equal(t.EndReason,'program');
            assert.equal(t.Incomplete,true);
            assert.equal(t.gpuiInterruptedText,body);
            assert.equal(saved.length,0);
        }
        console.log('Verified partial stream, draft and single request at '+action);
        process.exit(0);
    }
    if(action==='stream'){
        const events=readFileSync(join(state,'events.log'),'utf8').trim().split('\n').map(l=>l.split(' '));
        const t=Object.fromEntries(events.map(([stamp,kind])=>[kind,Number(stamp)]));
        assert.equal(requests.length,7);
        assert(t['request-2']-t['request-1']>=980 && t['request-3']-t['request-2']>=1980);
        assert(t.cancelled>t['request-4']&&t.cancelled<t['request-5']);
        assert.deepEqual(requests[1],requests[2]);
        assert.deepEqual(requests[2],requests[3]);
        assert.deepEqual(requests[3].input.filter(o=>o.type==='function_call_output').map(o=>[o.call_id,o.output]),[['once','用户选择：做推导']]);
        assert.equal(Turns.length,4);
        assert.equal(Turns[0].Answer,'第一段已经到达。第二段也到达了。');
        assert.equal(Turns[1].EndReason,'user');
        assert.equal(Turns[1].gpuiInterruptedText,'中止前已收到的部分。');
        assert.equal(Turns[2].EndReason,'program');
        assert.equal(Turns[3].Answer,'手动重试成功。');
        assert.equal(header.Draft,'unsent');
        assert(!JSON.stringify(requests).includes('unsent'));
        assert(!JSON.stringify(Turns).includes('NEVER_SHOW_ME'));
        console.log('Verified streamed completion, two backoff intervals, preserved tool output, cancelled connection, click and keyboard retry, unsent draft.');
        process.exit(0);
    }
    if(action==='models'){
        const original=book.Conversations.find(c=>c.Header.Title==='models').Header;
        assert.deepEqual(requests.map(r=>[r.model,r.reasoning?.effort]),[['fixture','high'],['fixture','high'],['fixture','high'],['second',undefined]]);
        assert.equal(original.SelectedModelId,'second');
        assert.equal(original.SelectedReasoningEffort,'');
        assert.equal(original.Permission,2);
        assert.deepEqual(original.ContextUsage,{Model:'second',InputTokens:60,OutputTokens:7,ContextWindow:2000});
        assert.notEqual(original.Id,header.Id);
        assert.equal(header.SelectedModelId,'fixture');
        assert.equal(header.SelectedReasoningEffort,'');
        assert.equal(header.Draft,'fresh');
        assert.equal(original.Draft,'retained');
        console.log('Verified connection defaults, model choice, effort, original turn, usage, unavailable selection and new session.');
        process.exit(0);
    }
    if(action==='attachments'){
        assert.equal(requests.length,8);
        assert.equal(Turns.length,2);
        const [first,second]=Turns;
        const values=i=>requests[i].input.filter(x=>x.type==='function_call_output').map(o=>JSON.parse(o.output));
        const [list,snapshot,directory,live]=values(4);
        assert.equal(list.total,2);
        assert.equal(list.items[0].source_form.purpose,'背景材料');
        assert.equal(list.items[0].source_form.field_id,'docs');
        assert.equal(list.items[1].reference_kind,'directory');
        assert.equal(snapshot.content,'快照 proof.md');
        const details=first.Segments.filter(t=>t.Kind==='activity').map(t=>t.Details).join('');
        assert(!details.includes(snapshot.content)&&details.includes('目录快照'));
        assert.equal(directory.entries[0].name,'current.txt');
        assert.equal(live.content,'实时版本');
        assert.equal(first.InputReplies[0].Files.length,2);
        assert.equal(first.InputReplies[0].Attachments.docs.length,2);
        assert.equal(first.EndReason,null);
        assert.equal(second.Question,'');
        assert.equal(second.SentAnnotations[0].Files[0].Name,'ordinary.txt');
        assert.equal(second.Answer,'已收到单独的附件。');
        assert.equal(values(7)[1].content,'快照 ordinary.txt');
        assert.deepEqual(header.Entries.map(e=>e.Id),['private.md']);
        assert(!JSON.stringify(requests).includes('private.md'));
        assert(!JSON.stringify(requests).includes('remove.md'));
        assert(!JSON.stringify(requests.slice(0,5)).includes('ordinary.txt'));
        assert(requests.every(r=>r.tools.some(t=>t.name==='read_attachment')));
        console.log('Verified selected snapshots, scoped live folder, skipped entries, form identity and file-only message.');
        process.exit(0);
    }
    if(action==='decision-stop'){
        assert.equal(requests.length,1);
        assert.equal(Turns.length,1);
        assert.equal(Turns[0].EndReason,'user');
        console.log('Verified Stop retired the decision without a reply.');process.exit(0);
    }
    if(action==='decision'){
        assert.equal(header.Draft,'retained');
        assert.equal(requests.length,4);
        assert.equal(Turns.length,1);
        assert.equal(Turns[0].Answer,'好的，按你的决定继续。');
        const outputs=requests.at(-1).input.filter(x=>x.type==='function_call_output');
        assert.deepEqual(outputs.map(x=>x.call_id),['ask-0','ask-1','ask-2']);
        assert.deepEqual(outputs.map(x=>x.output),['用户选择：做推导','用户意见：alternate','用户关闭了询问，未作决定；不要擅自代选。']);
        console.log('Verified named decision, typed feedback, and dismissal.');
        process.exit(0);
    }
    assert.equal(requests.length,6);
    assert.equal(Turns.length,2);
    const [first,second]=Turns;
    if(existsSync(join(state,'form-only'))){
        assert.equal(second.Question,'提交填写的答案');
        assert.equal(second.Prompt,'');
        const actual=requests[5].input.at(-1).content;
        assert(actual.includes('本次提交消息标识：'+second.Id));
        assert(!actual.includes('提交填写的答案'));
    }
    assert.equal(first.InputReplies.length,2);
    assert.deepEqual(first.InputReplies[0].Values,{'radio:next':'proof','text:step':'3','checkbox:detail':'true'});
    assert.deepEqual(first.InputReplies[1].Values,{'textarea:question':'why'});
    assert.equal(first.Segments.filter(t=>t.Kind==='final').length,3);
    assert.equal(first.Segments.filter(t=>t.Text==='已查看项目目录').length,3);
    assert.equal(first.Segments.filter(t=>t.Text==='本轮需要用户确认').length,2);
    assert.equal(first.EndReason,null);
    assert.deepEqual(second.texeedFormSubmissionsV1,[{TurnId:first.Id,Values:{'text:result':'42','checkbox:checked':'true'}}]);
    assert.equal(first.texeedFormManualReopenV1,second.Id);
    assert.equal(first.texeedFormDraftV1['text:result'],'421');
    assert.equal(header.Draft,'draft');
    assert.match(requests[2].input.at(-1).content,/proof/);
    assert.match(requests[4].input.at(-1).content,/why/);
    assert.match(requests[5].input.at(-1).content,/42/);
    assert.equal(second.Answer,scenarios[3].answer);
    console.log('Verified requests, two confirmations, practice submission, unlock and separate drafts.');
}
