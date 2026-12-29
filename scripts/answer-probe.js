function check(ok,message){if(!ok)throw Error(message)}
function enter(){draft.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',ctrlKey:true,bubbles:true,cancelable:true}))}
function fill(id,value){
    const field=reading.querySelector('[name="'+id+'"]');
    field.value=value;field.dispatchEvent(new Event("input",{bubbles:true}))
}
try {
    const gutter=draft.parentElement.querySelector('pre');
    check(!draft.value&&gutter.textContent==='123','empty gutter');
    draft.value='x'.repeat(240);draft.dispatchEvent(new Event('input'));
    check(gutter.children.length===1&&gutter.firstChild.offsetHeight>=66,'wrapped line numbering');
    draft.value='';draft.dispatchEvent(new Event('input'));
    check(gutter.textContent==='123','numbering after reset');
    currency.checked=true;currency.dispatchEvent(new Event('change'));
    const type=(field,inputType)=>field.dispatchEvent(new InputEvent('beforeinput',{data:'￥x£',inputType,bubbles:true,cancelable:true}));
    check(type(draft,'insertFromPaste'),'paste changed');
    check(type(modal.querySelector('textarea'),'insertText'),'decision changed');
    check(!type(draft,'insertText')&&draft.value==='$x$','typed text was not converted');
    draft.value='';draft.dispatchEvent(new Event('input'));
    currency.checked=false;currency.dispatchEvent(new Event('change'));
    const lamp=document.querySelector('.tab-lamp');
    check(!lamp.hidden,'missing waiting indicator');
    draft.value='pending';draft.dispatchEvent(new Event('input'));
    check(!lamp.hidden&&!waiting(),'draft ended the pending turn');
    draft.value='';draft.dispatchEvent(new Event('input'));
    enter();
    check(waiting()&&!state.ended&&!notice.hidden,'shortcut ended the wait');
    reading.querySelector('[value="proof"]').click();fill("text:step","3");
    reading.querySelector('button[type="submit"]').click();
    check(!lamp.hidden,'missing second wait');
    fill("textarea:question","why");reading.querySelector('button[type="submit"]').click();
    check(lamp.hidden,'practice should not wait');
    check(state.step===2&&state.saved.length===2,'missing confirmations');
    enter();check(!notice.hidden&&state.history.length===0,'sent an empty message');
    fill("text:result","42");
    reading.querySelector('[name="checkbox:checked"]').click();
    submit.click();
    check(state.saved[2]['text:result']==='42' && state.history[0]==='提交填写的答案','wrong answer');
    check(JSON.parse(localStorage.getItem(key)).history.length===1,'lost question');
    check(document.querySelector('#recent nav a').title.includes('最后发送：'),'missing recent tooltip');
    const locked=reading.querySelector('[name="text:result"]');
    const panel=reading.querySelector('.unlock');
    const keydown=(el,key)=>el.dispatchEvent(new KeyboardEvent('keydown',{key,cancelable:true,bubbles:true}));
    const top=locked.getBoundingClientRect().top;
    check(locked.readOnly && !panel.matches(':popover-open'),'not initially locked');
    locked.dispatchEvent(new MouseEvent('mouseup',{button:2}));
    check(!panel.matches(':popover-open'),'right button');
    locked.click();
    check(panel.matches(':popover-open') && locked.getBoundingClientRect().top===top,'popup moved the field');
    keydown(locked,'Tab');
    check(document.activeElement===panel.querySelector('button'),'missing unlock focus');
    keydown(document.activeElement,'Escape');
    check(!panel.matches(':popover-open') && document.activeElement===locked,'escape failed');
    const choice=reading.querySelector('[name="checkbox:checked"]').closest('label');
    keydown(choice,' ');
    panel.querySelector('button').click();
    const restored=reading.querySelector('[name="text:result"]');
    check(!restored.readOnly && restored.value==='42' && state.saved.length===3,'lost answers');
    fill("text:result","421");
    check(state.saved[2]['text:result']==='42','submission changed');
    submit.click();
    check(state.saved.length===4 && state.saved[3]['text:result']==='421','resubmission');
    reading.querySelector('[name="text:result"]').click();
    const ok=document.createElement("div");
    ok.style="position:fixed;left:0;bottom:0;width:5px;height:5px;background:#2ca75f;z-index:10000";
    document.body.append(ok);
}catch(e){document.documentElement.dataset.result=String(e)}
