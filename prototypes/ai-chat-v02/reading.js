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
  const turns = () => Array.from(pane.querySelectorAll('.message'));
  const top = el => el.getBoundingClientRect().top - pane.getBoundingClientRect().top;
  const saved = JSON.parse(localStorage.getItem(key + '.position') || 'null');
  const start = saved && turns()[saved.index];
  if (start) pane.scrollTop += top(start) + saved.offset;
  let timer;
  const save = () => {
    clearTimeout(timer);
    const items = turns();
    const index = Math.max(0, items.findLastIndex(item => top(item) <= 0));
    if (items[index]) localStorage.setItem(key + '.position',
      JSON.stringify({index, offset: -top(items[index])}));
  };
  pane.addEventListener('scroll', () => {
    clearTimeout(timer);
    timer = setTimeout(save, 300);
  });
  window.addEventListener('pagehide', save);
};
