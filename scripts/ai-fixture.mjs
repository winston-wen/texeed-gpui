// A loopback Responses endpoint. State and requests belong to a single disposable test run.
import {createServer} from 'node:http';
import {readFileSync,writeFileSync,mkdirSync,readdirSync,appendFileSync} from 'node:fs';
import {join} from 'node:path';
import assert from 'node:assert/strict';
import {DatabaseSync} from 'node:sqlite';
import {createHash} from 'node:crypto';
import scenarios from '../prototypes/ai-chat-v02/scenarios.js';
const [, ,state,action]=process.argv;
const dir=join(state,'ai');
const log=join(state,'sent.jsonl');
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
            const data=[{id:'fixture',display_name:'Fixture',supported_reasoning_levels:['low',{effort:'high'}],default_reasoning_level:'low',context_window:1000}];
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
        const {wait,answer}=scenarios[Math.min(turn,scenarios.length-1)];
        const decision=wait&&request.tools?.some(t=>t.name==='await_user_input');
        let item=decision?
            {type:'function_call',name:'await_user_input',arguments:'{}',call_id:'call-'+turn}:
            {type:'message',role:'assistant',content:[{type:'output_text',text:answer}]};
        if(request.input[0].content==='models'){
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
    const header=book.Conversations.find(c=>c.Header.Id===book.ActiveConversationId).Header;
    if(action==='history'){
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
    const requests=readFileSync(log,'utf8').trim().split('\n').map(line=>JSON.parse(line));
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
    if(action==='decision'){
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
    assert.equal(first.InputReplies.length,2);
    assert.deepEqual(first.InputReplies[0].Values,{'radio:next':'proof','text:step':'3','checkbox:detail':'true'});
    assert.deepEqual(first.InputReplies[1].Values,{'textarea:question':'why'});
    assert.equal(first.Segments.length,3);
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
