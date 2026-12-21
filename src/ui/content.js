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
    else if (key === 'F9') { e.preventDefault(); toggleReader(); return; }
    else if (key === 'Escape' && readerEl) { toggleReader(); return; }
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
  // Okuma modu (F9 ya da adres çubuğundaki kitap düğmesi): sayfadaki yazı reklamsız,
  // sade bir görünümde açılır. Sayfanın kendisine dokunulmaz; üstüne bir katman konur.
  // Katmana sadece metin, başlık, liste, resim ve bağlantı kopyalanır (betik ve olay yok).
  let readerEl = null;
  let readerOverflow = '';
  const KEEP = new Set(['P', 'H1', 'H2', 'H3', 'H4', 'H5', 'H6', 'UL', 'OL', 'LI', 'BLOCKQUOTE', 'PRE', 'CODE',
    'EM', 'STRONG', 'B', 'I', 'U', 'A', 'IMG', 'FIGURE', 'FIGCAPTION', 'BR', 'HR', 'TABLE', 'THEAD', 'TBODY',
    'TR', 'TD', 'TH', 'SUP', 'SUB', 'DL', 'DT', 'DD', 'MARK', 'SMALL', 'S', 'DEL', 'INS', 'KBD', 'Q', 'CITE', 'TIME']);
  const DROP = 'script,style,noscript,template,iframe,form,button,input,select,textarea,nav,aside,footer,' +
    'svg,canvas,video,audio,object,embed,dialog,[hidden],[aria-hidden="true"],[role="navigation"],[role="complementary"]';
  const NOISE = /(^|[\s_-])(share|social|related|comment|promo|advert|ads?|sponsor|newsletter|subscribe|cookie|banner|popup|modal|sidebar)([\s_-]|$)/i;
  const paragraphScore = (el) => {
    let score = 0;
    for (const p of el.querySelectorAll('p')) {
      const n = p.textContent.trim().length;
      if (n > 40) score += n;
    }
    return score;
  };
  const findArticle = () => {
    let best = null;
    let bestScore = 0;
    for (const el of document.querySelectorAll('article, main, [role="main"], [itemprop="articleBody"], .post-content, .entry-content, .article-body, #content')) {
      const score = paragraphScore(el);
      if (score > bestScore) { best = el; bestScore = score; }
    }
    if (bestScore < 600) {
      const parents = new Map();
      for (const p of document.querySelectorAll('p')) {
        const n = p.textContent.trim().length;
        if (n > 40 && p.parentElement) parents.set(p.parentElement, (parents.get(p.parentElement) || 0) + n);
      }
      for (const [el, score] of parents) if (score > bestScore) { best = el; bestScore = score; }
    }
    return bestScore >= 600 ? best : null;
  };
  const copyClean = (node, depth) => {
    if (depth > 40) return null;
    if (node.nodeType === 3) return document.createTextNode(node.data);
    if (node.nodeType !== 1 || node.matches(DROP)) return null;
    const hint = (typeof node.className === 'string' ? node.className : '') + ' ' + (node.id || '');
    if (NOISE.test(hint) && node.tagName !== 'ARTICLE') return null;
    const tag = node.tagName;
    if (tag === 'IMG') {
      const src = node.currentSrc || node.src;
      if (!/^(https?:|data:image\/)/i.test(src) || (node.naturalWidth && node.naturalWidth < 60)) return null;
      const img = document.createElement('img');
      img.src = src;
      img.alt = node.alt || '';
      return img;
    }
    const out = KEEP.has(tag) ? document.createElement(tag.toLowerCase()) : document.createDocumentFragment();
    if (tag === 'A' && /^https?:/i.test(node.href)) out.setAttribute('href', node.href);
    for (const child of node.childNodes) {
      const copy = copyClean(child, depth + 1);
      if (copy) out.append(copy);
    }
    // İçi boşalan bloklar atılır.
    if (out.nodeType === 1 && !['BR', 'HR', 'TD', 'TH'].includes(tag) && !out.textContent.trim() && !out.querySelector('img')) return null;
    return out;
  };
  const READER_CSS = `
    :host { all: initial; }
    .page { position: fixed; inset: 0; overflow: auto; background: var(--bg); color: var(--fg);
      font: 20px/1.7 Georgia, "Noto Serif", "DejaVu Serif", serif; }
    .col { max-width: 700px; margin: 0 auto; padding: 48px 24px 96px; }
    .site { font: 14px system-ui, sans-serif; color: var(--muted); margin-bottom: 8px; }
    h1.title { font-size: 34px; line-height: 1.25; margin: 0 0 28px; }
    h1, h2, h3, h4 { line-height: 1.3; }
    a { color: var(--link); }
    img { max-width: 100%; height: auto; display: block; margin: 20px auto; border-radius: 6px; }
    figcaption { font-size: 15px; color: var(--muted); text-align: center; }
    pre { overflow: auto; font-size: 15px; background: var(--code); padding: 12px; border-radius: 6px; }
    code { font-size: .9em; }
    blockquote { margin: 20px 0; padding-left: 18px; border-left: 3px solid var(--muted); color: var(--muted); }
    table { border-collapse: collapse; font-size: 16px; } td, th { border: 1px solid var(--code); padding: 4px 8px; }
    .close { position: fixed; top: 14px; right: 18px; font: 14px system-ui, sans-serif; padding: 8px 14px;
      border-radius: 8px; border: 1px solid var(--muted); background: var(--bg); color: var(--fg); cursor: pointer; }`;
  const toggleReader = () => {
    if (readerEl) {
      readerEl.remove();
      readerEl = null;
      document.documentElement.style.overflow = readerOverflow;
      updateDark();
      send('reader-off');
      return;
    }
    const article = findArticle();
    if (!article) { send('reader-none'); return; }
    const dark = forceDark || matchMedia('(prefers-color-scheme: dark)').matches;
    setStyle(false); // sayfanın renk çevirmesi okuma katmanını bozmasın
    readerEl = document.createElement('hafif-okuma');
    const root = readerEl.attachShadow({ mode: 'closed' });
    const style = document.createElement('style');
    style.textContent = READER_CSS + (dark
      ? ':host{--bg:#1e1f22;--fg:#e4e4e4;--muted:#9a9a9a;--link:#8ab4f8;--code:#2c2d31}'
      : ':host{--bg:#fbf8f1;--fg:#25221c;--muted:#6f6a60;--link:#1a5fb4;--code:#efe9dc}');
    const page = document.createElement('div');
    page.className = 'page';
    const col = document.createElement('div');
    col.className = 'col';
    const site = document.createElement('div');
    site.className = 'site';
    site.textContent = location.hostname.replace(/^www\./, '');
    col.append(site);
    const heading = (document.querySelector('h1') || {}).textContent || document.title;
    const body = copyClean(article, 0) || document.createDocumentFragment();
    const firstH1 = body.querySelector && body.querySelector('h1');
    if (!firstH1 && heading.trim()) {
      const h = document.createElement('h1');
      h.className = 'title';
      h.textContent = heading.trim();
      col.append(h);
    } else if (firstH1) firstH1.className = 'title';
    col.append(body);
    const close = document.createElement('button');
    close.className = 'close';
    close.textContent = 'Okuma modundan çık (Esc)';
    close.addEventListener('click', toggleReader);
    page.append(col);
    root.append(style, page, close);
    readerOverflow = document.documentElement.style.overflow;
    document.documentElement.style.overflow = 'hidden';
    document.documentElement.append(readerEl);
    readerEl.style.cssText = 'position:fixed!important;inset:0!important;z-index:2147483647!important;display:block!important';
    send('reader-on');
  };
  Object.defineProperty(window, '__hafifOku', { value: toggleReader });

  send('cosmetic');
})();
