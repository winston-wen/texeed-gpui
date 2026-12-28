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
