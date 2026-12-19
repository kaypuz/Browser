// Her sayfanın ana çerçevesine eklenir. Sadece sabit, zararsız mesajlar gönderir;
// tarayıcı sayfadan gelen hiçbir adrese ya da veriye güvenmez.
(() => {
  if (window.top !== window || !window.ipc) return;
  const HANDLE_RELOAD = __HANDLE_RELOAD__;
  const send = (message) => {
    try { window.ipc.postMessage(message); } catch (_) { /* sayfa ipc'yi bozmuş olabilir */ }
  };

  window.addEventListener('keydown', (e) => {
    const mod = e.ctrlKey || e.metaKey;
    const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    let action = null;
    if (mod && key === 'Tab') action = e.shiftKey ? 'prev-tab' : 'next-tab';
    else if (mod && !e.shiftKey && !e.altKey) {
      if (key === 't') action = 'new-tab';
      else if (key === 'w') action = 'close-tab';
      else if (key === 'l') action = 'focus-address';
      else if (key === 'r' && HANDLE_RELOAD) action = 'reload';
    } else if (e.altKey && !mod) {
      if (key === 'ArrowLeft') action = 'back';
      else if (key === 'ArrowRight') action = 'forward';
    } else if (key === 'F5' && HANDLE_RELOAD) action = 'reload';
    else if (key === 'F6') action = 'focus-address';

    if (action) {
      e.preventDefault();
      e.stopPropagation();
      send(action);
    }
  }, true);

  // Tek sayfalık uygulamalar (YouTube vb.) adresi sayfa yenilemeden değiştirir.
  const changed = () => send('url-changed');
  for (const name of ['pushState', 'replaceState']) {
    const original = history[name];
    history[name] = function (...args) {
      const result = original.apply(this, args);
      changed();
      return result;
    };
  }
  window.addEventListener('popstate', changed);
  window.addEventListener('hashchange', changed);
})();
