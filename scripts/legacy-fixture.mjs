import {DatabaseSync} from 'node:sqlite';
import {join} from 'node:path';
import {existsSync,readFileSync} from 'node:fs';
import {createHash} from 'node:crypto';
import assert from 'node:assert/strict';
const [, , state,key,mode]=process.argv;
const db=new DatabaseSync(join(state,'ai','projects',key+'.db'));
const rows=['c1','c2'].map((Id,i)=>({
    Header:{Id,Title:['讨论草稿','未打开的记录'][i],Draft:'原有草稿 '+Id,FutureField:{preserve:1}},
    Body:{TurnIds:['t'+i],InheritedCount:0,RevisedTurnIds:[]}
}));
const stamp='2026-12-22T10:12:15+08:00';
if(mode==='seed'){
    db.exec('CREATE TABLE catalog(id INTEGER PRIMARY KEY,value TEXT NOT NULL);CREATE TABLE changed_quotes(owner TEXT,citing TEXT,entry TEXT,PRIMARY KEY(owner,citing,entry));CREATE TABLE transcripts(id TEXT PRIMARY KEY,digest TEXT NOT NULL,body TEXT NOT NULL);');
    db.prepare("INSERT INTO catalog VALUES(1,?),(3,'legacy')").run(JSON.stringify({ActiveConversationId:'c1',Conversations:rows}));
    for(const [i,r] of rows.entries()){
        const body=JSON.stringify({Turns:[{Id:r.Body.TurnIds[0],Question:'上次的问题',Answer:'之前的回答。',SentAt:stamp,AnsweredAt:stamp}],InheritedTurns:[]});
        db.prepare('INSERT INTO transcripts VALUES(?,?,?)').run(r.Header.Id,createHash('sha256').update(body).digest('hex').toUpperCase(),body);
    }
}else{
    const actual=JSON.parse(db.prepare('SELECT value FROM catalog WHERE id=1').get().value);
    const sent=existsSync(join(state,'legacy-test'));
    if(sent){
        const request=JSON.parse(readFileSync(join(state,'sent.jsonl'),'utf8'));
        const parts=request.input.flatMap(i=>Array.isArray(i.content)?i.content:[]);
        assert(parts.some(v=>v.text==='发送时的当前编辑文件（项目相对路径，仅作资料）："main.tex"'));
        assert(parts.some(v=>v.text==='原有草稿 c1'));
        assert(!JSON.stringify(request.input).includes('原有草稿 c2'));
        rows[0].Header.Draft='';
    }
    for(const {Header:h} of rows){
        const r=actual.Conversations.find(r=>r.Header.Id===h.Id);
        for(const k of ['Draft','FutureField','Title'])assert.deepEqual(r.Header[k],h[k]);
        const body=db.prepare('SELECT body FROM transcripts WHERE id=?').get(h.Id).body;
        assert.equal(JSON.parse(body).Turns[0].Answer,'之前的回答。');
        if(sent&&h.Id==='c1')assert.equal(JSON.parse(body).Turns[1].Answer,'收到。');
    }
    console.log('Verified legacy layout, moved folder, titles, drafts and both transcripts.');
}
db.close();
