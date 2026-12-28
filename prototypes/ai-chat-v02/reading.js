// Drag the reading pane with both mouse buttons. Keep the native single-button
// actions and allow a wide inline table or code sample to pan independently.
(() => {
  const pane = document.querySelector('#reading');
  let drag, consume = false;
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
