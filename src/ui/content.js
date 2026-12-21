// Her sayfanın ana çerçevesine eklenir. Sadece sabit, zararsız mesajlar gönderir;
// tarayıcı sayfadan gelen hiçbir adrese ya da veriye güvenmez.
(() => {
  if (window.top !== window || !window.ipc) return;
  const HANDLE_RELOAD = __HANDLE_RELOAD__;
  const IS_MAC = /Mac/.test(navigator.platform);
  const send = (message) => {
    try { window.ipc.postMessage(message); } catch (_) { /* sayfa ipc'yi bozmuş olabilir */ }
  };

  window.addEventListener('keydown', (e) => {
    const mod = e.ctrlKey || e.metaKey;
    const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    let action = null;
    if (mod && key === 'Tab') action = e.shiftKey ? 'prev-tab' : 'next-tab';
    else if (mod && e.shiftKey && !e.altKey) {
      if (key === 'n') action = 'private-tab';
      else if (key === 'b') action = 'bookmarks-bar';
      else if (key === 'o') action = 'bookmarks';
      else if (key === 'a') action = 'tab-search';
      else if (key === 't') action = 'reopen-closed';
      else if (key === 'g') action = 'find-prev';
      else if (key === '+' || key === '=') action = 'zoom-in';
    } else if (mod && !e.altKey) {
      if (key === 't') action = 'new-tab';
      else if (key === 'w') action = 'close-tab';
      else if (key === 'l') action = 'focus-address';
      else if (key === 'd') action = 'bookmark';
      else if (key === (IS_MAC ? 'y' : 'h')) action = 'history';
      else if (key === 'r' && HANDLE_RELOAD) action = 'reload';
      else if (/^[1-9]$/.test(key)) action = 'tab-' + key;
      else if (key === 'f') action = 'find';
      else if (key === 'g') action = e.shiftKey ? 'find-prev' : 'find-next';
      else if (key === 'p') action = 'print';
      else if (key === 'j') action = 'downloads';
      else if (key === '+' || key === '=') action = 'zoom-in';
      else if (key === '-') action = 'zoom-out';
      else if (key === '0') action = 'zoom-reset';
    } else if (e.altKey && !mod) {
      if (key === 'ArrowLeft') action = 'back';
      else if (key === 'ArrowRight') action = 'forward';
    } else if (key === 'F5' && HANDLE_RELOAD) action = 'reload';
    else if (key === 'F6') action = 'focus-address';
    else if (key === 'F3') action = e.shiftKey ? 'find-prev' : 'find-next';
    else if (key === 'Escape' && findActive) send('find-close');

    if (action) {
      e.preventDefault();
      e.stopPropagation();
      send(action);
    }
  }, true);

  // Ctrl + fare tekerleği: yakınlaştır / uzaklaştır (site başına saklanır).
  let lastWheel = 0;
  window.addEventListener('wheel', (e) => {
    if (!(e.ctrlKey || e.metaKey) || e.deltaY === 0) return;
    e.preventDefault();
    const now = Date.now();
    if (now - lastWheel < 120) return;
    lastWheel = now;
    send(e.deltaY < 0 ? 'zoom-in' : 'zoom-out');
  }, { passive: false, capture: true });

  // Sayfada bul (Ctrl+F). Bütün eşleşmeler sarı, seçili olan turuncu boyanır.
  let findActive = false;
  let findQuery = '';
  let findRanges = [];
  let findIndex = -1;
  const HL = typeof CSS !== 'undefined' && CSS.highlights && typeof Highlight !== 'undefined';
  const FIND_STYLE = 'hafif-bul-stil';
  const MAX_MATCHES = 2000;
  const findStyle = () => {
    if (!HL || document.getElementById(FIND_STYLE)) return;
    const el = document.createElement('style');
    el.id = FIND_STYLE;
    el.textContent = '::highlight(hafif-bul){background-color:#fde047;color:#000}' +
      '::highlight(hafif-bul-secili){background-color:#f97316;color:#000}';
    (document.head || document.documentElement).appendChild(el);
  };
  const visible = (node) => {
    const el = node.parentElement;
    if (!el) return false;
    if (/^(SCRIPT|STYLE|NOSCRIPT|TEXTAREA|TEMPLATE)$/.test(el.tagName)) return false;
    return el.getClientRects().length > 0 && getComputedStyle(el).visibility !== 'hidden';
  };
  const collect = (query) => {
    const ranges = [];
    if (!query || !document.body) return ranges;
    const needle = query.toLocaleLowerCase();
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node && ranges.length < MAX_MATCHES; node = walker.nextNode()) {
      const text = node.data.toLocaleLowerCase();
      if (text.length !== node.data.length) continue; // harf sayısı değişen dillerde güvenli değil
      let at = text.indexOf(needle);
      if (at < 0 || !visible(node)) continue;
      while (at >= 0 && ranges.length < MAX_MATCHES) {
        const r = document.createRange();
        r.setStart(node, at);
        r.setEnd(node, at + needle.length);
        ranges.push(r);
        at = text.indexOf(needle, at + needle.length);
      }
    }
    return ranges;
  };
  const paint = () => {
    if (HL) {
      CSS.highlights.delete('hafif-bul');
      CSS.highlights.delete('hafif-bul-secili');
      if (findRanges.length) {
        CSS.highlights.set('hafif-bul', new Highlight(...findRanges));
        if (findIndex >= 0) CSS.highlights.set('hafif-bul-secili', new Highlight(findRanges[findIndex]));
      }
    } else {
      const sel = window.getSelection();
      sel.removeAllRanges();
      if (findIndex >= 0) sel.addRange(findRanges[findIndex]);
    }
    const r = findIndex >= 0 ? findRanges[findIndex] : null;
    if (r) {
      const box = r.getBoundingClientRect();
      if (box.top < 60 || box.bottom > innerHeight - 40 || box.left < 0 || box.right > innerWidth) {
        const el = r.startContainer.parentElement;
        if (el) el.scrollIntoView({ block: 'center', inline: 'nearest' });
      }
    }
    send('find:' + findRanges.length + ':' + (findIndex + 1));
  };
  Object.defineProperty(window, '__hafifBul', {
    value: (query, back) => {
      query = String(query || '');
      if (!query) {
        findActive = false; findQuery = ''; findRanges = []; findIndex = -1;
        if (HL) { CSS.highlights.delete('hafif-bul'); CSS.highlights.delete('hafif-bul-secili'); }
        return;
      }
      findStyle();
      findActive = true;
      if (query !== findQuery || !findRanges.length || !findRanges[0].startContainer.isConnected) {
        findQuery = query;
        findRanges = collect(query);
        // İlk eşleşme: ekranda görünenlerden ilki.
        findIndex = findRanges.length ? 0 : -1;
        const first = findRanges.findIndex((r) => r.getBoundingClientRect().bottom > 0);
        if (first > 0) findIndex = first;
        if (back && findIndex >= 0) findIndex = (findIndex - 1 + findRanges.length) % findRanges.length;
      } else if (findRanges.length) {
        findIndex = (findIndex + (back ? -1 : 1) + findRanges.length) % findRanges.length;
      }
      paint();
    },
  });

  // Sitenin simgesi (favicon): yer imlerinde, sekmede ve menüde gösterilir.
  let lastIcon = '';
  const sendIcon = () => {
    let href = '';
    const links = [...document.querySelectorAll('link[rel~="icon" i], link[rel="shortcut icon" i]')];
    const pick = links.find((l) => /\b(16|32)x\1\b/.test(l.getAttribute('sizes') || ''))
      || links.find((l) => !/\.svg(\?|$)/i.test(l.href)) || links[0];
    if (pick && /^https?:/.test(pick.href)) href = pick.href;
    else if (/^https?:/.test(location.origin)) href = location.origin + '/favicon.ico';
    if (href && href !== lastIcon && href.length <= 2048) {
      lastIcon = href;
      send('favicon:' + href);
    }
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', sendIcon);
  else sendIcon();
  window.addEventListener('load', sendIcon);

  // Ses: çalan sekme gösterilir, sessize alınan sekmede ses ve videolar susar.
  let muted = false;
  let audible = false;
  const media = () => document.querySelectorAll('audio, video');
  const checkAudio = () => {
    const now = [...media()].some((m) => !m.paused && !m.ended && m.readyState > 2 && (muted || (!m.muted && m.volume > 0)));
    if (now !== audible) { audible = now; send(now ? 'audio-on' : 'audio-off'); }
  };
  let audioTimer = 0;
  const audioChanged = (e) => {
    if (muted && e && e.target && e.target.muted === false && (e.target instanceof HTMLMediaElement)) e.target.muted = true;
    clearTimeout(audioTimer);
    audioTimer = setTimeout(checkAudio, 250);
  };
  for (const type of ['play', 'playing', 'pause', 'ended', 'volumechange', 'emptied']) {
    document.addEventListener(type, audioChanged, true);
  }
  Object.defineProperty(window, '__hafifSes', {
    value: (on) => { muted = !!on; for (const m of media()) m.muted = muted; audioChanged(); },
    configurable: false,
  });

  // Hafif menüsü açıkken sayfaya tıklamak menüyü kapatır.
  window.addEventListener('pointerdown', () => { if (window.__hafifMenu) send('page-click'); }, true);

  // Tek sayfalık uygulamalar (YouTube vb.) adresi sayfa yenilemeden değiştirir.
  const changed = () => { send('url-changed'); setTimeout(sendIcon, 500); };
  for (const name of ['pushState', 'replaceState']) {
    const original = history[name];
    history[name] = function (...args) {
      const result = original.apply(this, args);
      changed();
      return result;
    };
  }
  // Video tam ekrana alınınca tarayıcı penceresi de tam ekrana geçsin.
  document.addEventListener('fullscreenchange', () => {
    send(document.fullscreenElement ? 'fullscreen-on' : 'fullscreen-off');
  });
  document.addEventListener('webkitfullscreenchange', () => {
    send(document.webkitFullscreenElement ? 'fullscreen-on' : 'fullscreen-off');
  });
  window.addEventListener('popstate', changed);
  window.addEventListener('hashchange', changed);

  // "Koyu temada her siteyi karart": sayfanın renkleri ters çevrilir, resim ve
  // videolar ikinci kez çevrilerek eski haline döner. Zaten koyu olan sayfaya dokunulmaz.
  const DARK_ID = 'hafif-koyu-mod';
  const DARK_CSS =
    'html{filter:invert(1) hue-rotate(180deg)!important;background-color:#fff}' +
    'img,video,picture,canvas,iframe,embed,object,svg image,[style*="background-image"]' +
    '{filter:invert(1) hue-rotate(180deg)!important}';
  let forceDark = __FORCE_DARK__;

  const setStyle = (on) => {
    let el = document.getElementById(DARK_ID);
    if (on && !el) {
      el = document.createElement('style');
      el.id = DARK_ID;
      el.textContent = DARK_CSS;
      (document.head || document.documentElement).appendChild(el);
    } else if (!on && el) {
      el.remove();
    }
  };
  const luminance = (el) => {
    const parts = (getComputedStyle(el).backgroundColor.match(/[\d.]+/g) || []).map(Number);
    if (parts.length < 3 || (parts.length > 3 && parts[3] === 0)) return null; // saydam
    return (0.2126 * parts[0] + 0.7152 * parts[1] + 0.0722 * parts[2]) / 255;
  };
  const pageIsDark = () => {
    for (const el of [document.body, document.documentElement]) {
      if (!el) continue;
      const l = luminance(el);
      if (l !== null) return l < 0.4;
    }
    return false;
  };
  const updateDark = () => {
    if (!forceDark) return setStyle(false);
    if (document.readyState === 'loading') return setStyle(true);
    setStyle(false); // sayfanın kendi rengine bak
    setStyle(!pageIsDark());
  };
  Object.defineProperty(window, '__hafifKoyu', {
    value: (on) => { forceDark = !!on; updateDark(); },
  });
  updateDark();
  document.addEventListener('DOMContentLoaded', updateDark);

  // Reklam kutularını gizleme (kozmetik filtreler). Tarayıcı, bu sayfanın adresine göre
  // gizlenecek öğeleri `__hafifGizle` ile gönderir. Genel kurallar için sayfadaki sınıf ve
  // kimlik adları bildirilir; tarayıcı sadece bunlara uyan seçicileri geri yollar.
  const HIDE_ID = 'hafif-gizle';
  const seenNames = new Set();
  let wantNames = false;
  let namesTimer = 0;
  const hideStyle = () => {
    let el = document.getElementById(HIDE_ID);
    if (!el) {
      el = document.createElement('style');
      el.id = HIDE_ID;
      (document.head || document.documentElement).appendChild(el);
    }
    return el;
  };
  const collectNames = (root) => {
    const classes = [];
    const ids = [];
    const visit = (el) => {
      if (el.id && !seenNames.has('#' + el.id)) { seenNames.add('#' + el.id); ids.push(el.id); }
      const list = el.classList;
      if (list) {
        for (const c of list) {
          if (!seenNames.has('.' + c)) { seenNames.add('.' + c); classes.push(c); }
        }
      }
    };
    if (root.nodeType === 1) {
      visit(root);
      for (const el of root.querySelectorAll('[id],[class]')) visit(el);
    }
    return { classes, ids };
  };
  const pending = { c: [], i: [] };
  const flushNames = () => {
    namesTimer = 0;
    if (!pending.c.length && !pending.i.length) return;
    const body = JSON.stringify({ c: pending.c.slice(0, 4000), i: pending.i.slice(0, 4000) });
    pending.c = [];
    pending.i = [];
    send('cosmetic-names:' + body);
  };
  const queueNames = (root) => {
    if (!wantNames || !root) return;
    const { classes, ids } = collectNames(root);
    pending.c.push(...classes);
    pending.i.push(...ids);
    if (!namesTimer && (pending.c.length || pending.i.length)) namesTimer = setTimeout(flushNames, 300);
  };
  let observer = null;
  const watch = () => {
    if (observer || !wantNames || !document.documentElement) return;
    queueNames(document.documentElement);
    observer = new MutationObserver((records) => {
      for (const r of records) {
        if (r.type === 'attributes') queueNames(r.target);
        else for (const n of r.addedNodes) queueNames(n);
      }
    });
    observer.observe(document.documentElement, {
      childList: true, subtree: true, attributes: true, attributeFilter: ['class', 'id'],
    });
  };
  Object.defineProperty(window, '__hafifGizle', {
    value: (css, names) => {
      if (css === null) {
        const el = document.getElementById(HIDE_ID);
        if (el) el.remove();
        wantNames = false;
        if (observer) { observer.disconnect(); observer = null; }
        return;
      }
      if (css) hideStyle().textContent += css;
      if (names && !wantNames) {
        wantNames = true;
        if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', watch);
        else watch();
      }
    },
  });
  send('cosmetic');
})();
