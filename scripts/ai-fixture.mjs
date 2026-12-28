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
if (action==='serve'){
    mkdirSync(dir,{recursive:true});
    let turn=0;
    const server=createServer(async(req,res)=>{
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
        if(request.input[0].content==='decide'){
            assert(request.tools.some(t=>t.name==='ask_user'));
            if(turn<3)item={type:'function_call',name:'ask_user',arguments:JSON.stringify(scenarios.decision),call_id:'ask-'+turn};
            else item={type:'message',role:'assistant',content:[{type:'output_text',text:'好的，按你的决定继续。'}]};
            turn++;
        }else if (!decision)turn++;
        res.writeHead(200,{'Content-Type':'text/event-stream'});
        res.end('data: '+JSON.stringify({type:'response.completed',response:{output:[item]}})+'\n\n');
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
