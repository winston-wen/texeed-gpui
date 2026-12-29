// Drag the reading pane with both mouse buttons. Keep the native single-button
// actions and allow a wide inline table or code sample to pan independently.
(() => {
  const pane = document.querySelector('#reading');
  const activity = new WeakMap();
  document.addEventListener('scroll', ({target}) => {
    if (!(target instanceof HTMLElement)) return;
    clearTimeout(activity.get(target));
    if (!activity.has(target)) target.dataset.scrolling = '';
    activity.set(target, setTimeout(() => {
      delete target.dataset.scrolling;
      activity.delete(target);
    }, 500));
  }, {capture:true, passive:true});
  let drag, consume = false, auto;
  const stop = () => {
    if(!auto)return;
    cancelAnimationFrame(auto.frame);
    auto.marker.remove();
    auto=null;
  };
  function advance(now){
    const a=auto;
    if(!a)return;
    const speed=Math.sign(a.dy)*Math.min(1800,4*Math.max(0,Math.abs(a.dy)-12));
    const max=pane.scrollHeight-pane.clientHeight;
    a.frame=0;
    if(!speed || (speed<0?pane.scrollTop<=0:pane.scrollTop>=max))return;
    a.y+=speed*Math.min(0.1,(now-a.time)/1000);
    a.time=now;
    pane.scrollTop=Math.max(0,Math.min(a.y,max));
    a.frame=requestAnimationFrame(advance)
  }
  window.addEventListener('mousedown',event=>{
    if(auto){
      stop();consume=true;event.preventDefault();event.stopImmediatePropagation();return
    }
    if(!pane.contains(event.target)||event.button!==1)return;
    // Prevent Edge's native autoscroll from latching on a form control.
    event.preventDefault();
    if(event.shiftKey||event.ctrlKey||event.metaKey||event.altKey||
        event.target.closest('button,a,input,select,textarea,[contenteditable=true]')||pane.scrollHeight<=pane.clientHeight)return;
    for(let el=event.target;el!==pane;el=el.parentElement){
      const s=getComputedStyle(el);
      if(el.scrollHeight>el.clientHeight&&/auto|scroll/.test(s.overflowY)||
         el.scrollWidth>el.clientWidth&&/auto|scroll/.test(s.overflowX))return
    }
    const b=pane.getBoundingClientRect(),marker=document.createElement('div');
    marker.setAttribute('aria-hidden','true');
    marker.dataset.autoScroll='true';
    const clamp=(n,min,max)=>Math.min(max-25,Math.max(min+25,n));
    marker.style.cssText='position:fixed;z-index:100;pointer-events:none;border:1px solid #3c3c3c96;background:#dbdbdbeb;border-radius:50%;width:48px;height:48px;transform:translate(-50%,-50%)';
    marker.style.top=clamp(event.clientY,b.top,b.bottom)+'px';
    marker.style.left=clamp(event.clientX,b.left,b.right)+'px';
    marker.innerHTML='<svg viewBox="0 0 48 48"><circle cx="24" cy="24" r="2.6" fill="#333"/><path d="M20 14L24 9L28 14 M20 34L24 39L28 34" fill="none" stroke="#333" stroke-width="3" stroke-linecap="round"/></svg>';
    document.body.append(marker);
    auto={marker,origin:event,held:true,moved:false,frame:0};
    event.preventDefault();event.stopImmediatePropagation()
  },true);
  window.addEventListener('mousemove',event=>{
    if(!auto)return;
    auto.dy=event.clientY-auto.origin.clientY;
    if(Math.hypot(event.clientX-auto.origin.clientX,auto.dy)>12)auto.moved=true;
    if(!auto.frame){
      auto.y=pane.scrollTop;
      auto.time=performance.now();
      auto.frame=requestAnimationFrame(advance)
    }
  },true);
  window.addEventListener('mouseup',e=>{
    if(auto?.held&&e.button===1){
      auto.held=false;
      if(auto.moved)stop();
      e.preventDefault();e.stopImmediatePropagation()
    }
  },true);
  window.addEventListener('wheel',stop,true);
  window.addEventListener('blur',stop);
  window.addEventListener('keydown',e=>{
    if(!auto)return;
    stop();
    if(e.key==='Escape'){e.preventDefault();e.stopImmediatePropagation()}
  },true);
  function reset() {
    if (drag) pane.style.cursor = drag.cursor;
    drag = null;
  }
  pane.addEventListener('mousedown', event => {
    if ((event.buttons & 3) !== 3) { consume = false; return; }
    let target = event.target;
    while (target !== pane && (target.scrollWidth <= target.clientWidth ||
        !['auto','scroll'].includes(getComputedStyle(target).overflowX))) {
      target = target.parentElement;
    }
    if (target.scrollWidth <= target.clientWidth && pane.scrollHeight <= pane.clientHeight) return;
    drag = {x:event.clientX, y:event.clientY, target, cursor:pane.style.cursor};
    consume = true;
    pane.style.cursor = 'grabbing';
    event.preventDefault();
    event.stopPropagation();
  }, true);
  window.addEventListener('mousemove', event => {
    if (!drag) return;
    if ((event.buttons & 3) !== 3) { reset(); return; }
    pane.scrollTop += drag.y - event.clientY;
    drag.target.scrollLeft += drag.x - event.clientX;
    drag.x = event.clientX;
    drag.y = event.clientY;
    event.preventDefault();
  }, true);
  window.addEventListener('mouseup', () => reset(), true);
  window.addEventListener('blur', () => {reset(); consume=false;});
  for (const name of ['contextmenu','click']) pane.addEventListener(name,event=>{
    if (consume && (name==='contextmenu'||event.detail !== 0)) {
      event.preventDefault();
      event.stopImmediatePropagation();
    }
  }, true);
})();

// Each demo session has a separate viewport. Retain the top question and
// its local offset even when form controls above it change their height.
window.restoreReadingPosition = key => {
  const pane = document.querySelector('#reading');
  const turns = () => Array.from(pane.querySelectorAll('.message'), el =>
    el.hidden ? el.nextElementSibling : el);
  const top = el => el.getBoundingClientRect().top - pane.getBoundingClientRect().top;
  const saved = JSON.parse(localStorage.getItem(key + '.position') || 'null');
  const start = saved && turns()[saved.index];
  if (start) pane.scrollTop += top(start) + saved.offset;
  let timer;
  const save = () => {
    clearTimeout(timer);
    const items = turns();
    const index = Math.max(0, items.findLastIndex(item => !item.hidden && top(item) <= 0));
    if (items[index]) localStorage.setItem(key + '.position',
      JSON.stringify({index, offset: -top(items[index])}));
  };
  pane.addEventListener('scroll', () => {
    clearTimeout(timer);
    timer = setTimeout(save, 300);
  });
  window.addEventListener('pagehide', save);
};

// Folding does not replace the form elements or clear partially entered answers.
window.attachTurnGroups = (key, pane) => {
  const rows = Array.from(pane.querySelectorAll('.number'));
  const folds = JSON.parse(localStorage.getItem(key + '.folds') || '{}');
  const range = i => {
    let a = i, b = i;
    while (a && folds[a-1] === folds[i]) a--;
    while (b+1 < rows.length && folds[b+1] === folds[i]) b++;
    return [a,b];
  };
  function toggle(i, group) {
    const old = rows[i].getBoundingClientRect().top;
    let target = i;
    if (group || folds[i] > 0) {
      const [a,b] = range(i);
      target = a;
      const id = folds[i] > 0 ? 0 : Date.now();
      for(let n=a; n<=b; n++) folds[n] = id;
    } else if (folds[i] === 0) delete folds[i];
    else {
      const left = folds[i-1], right = folds[i+1];
      folds[i] = left || right || 0;
      if (left && right) for(let n=i+1;folds[n] === right;n++) folds[n] = left;
      if (folds[i]) target = range(i)[0];
    }
    localStorage.setItem(key + '.folds', JSON.stringify(folds));
    refresh();
    pane.scrollTop += rows[target].getBoundingClientRect().top - old;
    (group && rows[target].querySelector('button') || rows[target]).focus({preventScroll:true});
  }
  function action(el,i,hint) {
    el.tabIndex = 0;
    el.ondblclick = e => {e.stopPropagation();toggle(i,hint)};
    el.onkeydown = e => {
      if (e.key !== 'Enter' && e.key !== ' ') return;
      e.preventDefault();e.stopPropagation();
      if (!e.repeat) toggle(i,hint);
    };
    if (!hint) return;
    el.onpointerdown = e => {
      if (e.buttons !== 1) return;
      el.setPointerCapture(e.pointerId);
      let moved = false;
      const stop = () => {el.onpointermove=null};
      el.onlostpointercapture = stop;
      el.onpointermove = m => {
        const x=Math.abs(m.clientX-e.clientX), y=Math.abs(m.clientY-e.clientY);
        const t=m.timeStamp-e.timeStamp, near=x*x+y*y<=16;
        if(m.buttons!==1 || t>800 || x>28 || y>8 || (t<450 && !near)) return stop();
        if(x>=8) moved=true;
        if(moved && near) {stop();toggle(i,true)}
      };
    };
  }
  function refresh(){
    rows.forEach((row,i)=>{
      const hidden=folds[i] !== undefined, compact=folds[i]>0;
      const [a,b]=hidden?range(i):[i,i];
      row.previousElementSibling.hidden=hidden;
      for(let p=row.nextElementSibling;p&&!p.classList.contains('message');p=p.nextElementSibling) p.hidden=hidden;
      row.hidden=compact && i!==a;
      row.textContent=compact?'['+(a+1)+(b===a+1?', ':' ~ ')+(b+1)+']':'['+(i+1)+']';
      row.title=compact?'双击展开为逐条折叠':hidden?'双击展开这一轮':'双击收起本轮回答';
      action(row,i,false);
      if(a<b && (i===a||i===b)){
        const hint=document.createElement('button');
        hint.type='button';hint.textContent=compact?'展开':'收纳';
        row.append(hint);
        action(hint,i,true);
      }
    });
  }
  refresh();
  return i => {
    if (!rows[i]) return;
    if (folds[i] !== undefined) {
      if (folds[i] > 0) {
        const [a,b] = range(i);
        for (let n=a; n<=b; n++) folds[n]=0;
      }
      delete folds[i];
      localStorage.setItem(key + '.folds', JSON.stringify(folds));
      refresh();
    }
    const message = rows[i].previousElementSibling;
    pane.scrollTop += message.getBoundingClientRect().top - pane.getBoundingClientRect().top;
  };
};
