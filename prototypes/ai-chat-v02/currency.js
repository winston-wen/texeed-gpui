// Listen after the editor's own undo bookkeeping. Leave paste and selection
// restoration to the native field. Exercise answers and decisions opt out.
(() => {
  const selector = document.currentScript.dataset.fields;
  document.addEventListener('beforeinput', event => {
    const field = event.target;
    if (!(field instanceof HTMLTextAreaElement) || !field.matches(selector) ||
        field.disabled || field.readOnly || event.defaultPrevented || !event.cancelable ||
        event.isComposing || event.inputType !== 'insertText' || !event.data ||
        localStorage.getItem('texeed.replaceCurrencySymbols') !== '1') return;
    const value = event.data.replace(/\p{Sc}/gu, '$');
    if (value === event.data) return;
    event.preventDefault();
    field.setRangeText(value, field.selectionStart, field.selectionEnd, 'end');
    field.dispatchEvent(new InputEvent('input', {bubbles:true, inputType:'insertText',data:value}));
  });
})();
