(() => {
  if (globalThis.__tr) return;
  const refs = new Map(), ids = new WeakMap(), secrets = new WeakSet();
  let n = 0;
  const SKIP = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'HEAD', 'SVG']);
  const ROLES = new Set(['button', 'link', 'checkbox', 'radio', 'tab', 'menuitem', 'option', 'switch', 'combobox', 'textbox', 'searchbox']);
  const FIELD = 'input,textarea,select,[contenteditable=""],[contenteditable=true]';
  const clean = s => (s || '').replace(/\s+/g, ' ').trim();
  const cut = (s, m) => s.length > m ? s.slice(0, m) + '…' : s;
  const quote = s => '"' + s.replace(/"/g, "'") + '"';

  function isSecret(el) {
    if (el.tagName !== 'INPUT') return false;
    const ac = el.autocomplete || '';
    if (el.type === 'password' || ac.startsWith('cc-') || ac === 'one-time-code') secrets.add(el);
    return secrets.has(el);
  }
  function kind(el) {
    const t = el.tagName, role = el.getAttribute('role');
    if (t === 'INPUT') {
      if (el.type === 'hidden') return null;
      if (['submit', 'button', 'reset', 'image'].includes(el.type)) return 'button';
      if (['checkbox', 'radio', 'file'].includes(el.type)) return el.type;
      return ['text', ''].includes(el.type) ? 'textbox' : el.type + ' box';
    }
    if (t === 'TEXTAREA') return 'textbox';
    if (t === 'SELECT') return 'select';
    if (role && ROLES.has(role)) return role;
    if (t === 'A' && el.hasAttribute('href')) return 'link';
    if (t === 'BUTTON' || t === 'SUMMARY') return 'button';
    if (el.isContentEditable && !el.parentElement?.isContentEditable) return 'textbox';
    if (el.hasAttribute('onclick')) return 'clickable';
    if (t !== 'LABEL' && t !== 'HTML' && t !== 'BODY' && getComputedStyle(el).cursor === 'pointer' && el.parentElement
        && getComputedStyle(el.parentElement).cursor !== 'pointer'
        && !el.closest('a[href],button,label') && !el.querySelector('a[href],button,' + FIELD)) return 'clickable';
    return null;
  }
  // "Issues 220 (220)": the second number is there for screen readers only.
  const label = el => fullLabel(el).replace(/(\S+) \(\1\)/g, '$1');
  // Last resort for icon buttons: the name of the icon, such as "copy icon".
  function iconName(el) {
    for (const i of el.querySelectorAll('svg,i,span')) {
      const m = /(?:^|\s)(?:octicon|fa|bi|lucide|icon|mdi)-([a-z][a-z0-9-]+)/.exec(i.getAttribute('class') || '');
      if (m) return m[1].replace(/-/g, ' ') + ' icon';
    }
    return '';
  }
  function fullLabel(el) {
    const named = attr => (el.getAttribute(attr) || '').split(/\s+/).filter(Boolean)
      .map(i => el.getRootNode().getElementById?.(i)?.textContent).join(' ');
    const by = named('aria-labelledby');
    const field = el.matches(FIELD);
    const isBtn = el.tagName === 'INPUT' && ['submit', 'button', 'reset'].includes(el.type);
    return clean(el.getAttribute('aria-label')) || clean(by)
      || (isBtn ? clean(el.value) || el.type : '')
      || (field ? clean([...(el.labels || [])].map(l => l.innerText).join(' ')) || clean(el.placeholder) : clean(el.innerText))
      || clean(el.title) || clean(el.querySelector?.('img[alt]')?.alt) || clean(el.querySelector?.('svg title')?.textContent)
      || clean(el.querySelector?.('[aria-label]')?.getAttribute('aria-label')) || clean(el.dataset?.tooltip)
      || clean(named('aria-describedby')) || clean(el.name) || iconName(el) || (el.tagName === 'A' ? 'to ' + cut(el.getAttribute('href') || '', 60) : '');
  }
  function refOf(el) {
    let id = ids.get(el);
    if (!id) { id = 'e' + (++n); ids.set(el, id); refs.set(id, new WeakRef(el)); }
    return id;
  }
  function describe(el, k, max = 300) {
    let s = `[${refOf(el)} ${k} ${quote(cut(label(el), max))}`;
    if (k === 'select') {
      s += ` value=${quote(clean(el.selectedOptions[0]?.text))} options=${quote([...el.options].slice(0, 20).map(o => clean(o.text)).join(', ') + (el.options.length > 20 ? ', …' : ''))}`;
    } else if (k === 'checkbox' || k === 'radio' || k === 'switch') {
      if (el.checked || el.getAttribute('aria-checked') === 'true') s += ' checked';
    } else if ((el.tagName === 'INPUT' && k !== 'button' && k !== 'file') || el.tagName === 'TEXTAREA') {
      if (el.value) s += isSecret(el) ? ' (filled, hidden)' : ` value=${quote(cut(clean(el.value), 200))}`;
    }
    if (el.disabled || el.getAttribute('aria-disabled') === 'true') s += ' disabled';
    if (el.getAttribute('aria-expanded')) s += el.getAttribute('aria-expanded') === 'true' ? ' open' : ' closed';
    return s + ']';
  }
  function* everything(root) {
    for (const el of root.querySelectorAll('*')) { yield el; if (el.shadowRoot) yield* everything(el.shadowRoot); }
  }
  function mask() {
    for (const el of everything(document))
      if (el.tagName === 'INPUT' && isSecret(el)) el.style.setProperty('-webkit-text-security', 'disc', 'important');
  }
  function snapshot() {
    mask();
    const out = [];
    let cur = '', prefix = '';
    const flush = () => { const t = clean(cur); cur = ''; if (t) { out.push(prefix + t); prefix = ''; } };
    const kids = el => el.tagName === 'SLOT' && el.assignedNodes().length ? el.assignedNodes({ flatten: true })
      : (el.shadowRoot || el).childNodes;
    const visit = (node, hidden) => {
      if (node.nodeType === 3) { if (!hidden) cur += node.data; return; }
      if (node.nodeType !== 1 || SKIP.has(node.tagName.toUpperCase())) return;
      const st = getComputedStyle(node), t = node.tagName;
      if (st.display === 'none') return;
      hidden = st.visibility !== 'visible';
      if (t === 'BR') return flush();
      const block = !/^(inline|contents)/.test(st.display);
      const cell = t === 'TD' || t === 'TH';
      if (!hidden) {
        if (t === 'IFRAME') { flush(); out.push(`(embedded frame, not readable: ${cut(node.src || 'inline', 100)})`); return; }
        const k = kind(node);
        if (k) {
          if (block && !cell) flush();
          // A link around a whole card: name it briefly, then read the card as normal text.
          const long = !node.matches(FIELD) && clean(node.innerText).length > 300;
          cur += ' ' + describe(node, k, long ? 40 : 300) + ' ';
          if (!long) { if (block && !cell) flush(); return; }
        }
        if ((t === 'TIME' || t === 'RELATIVE-TIME') && node.getAttribute('datetime')) {
          const shown = clean(node.shadowRoot?.textContent) || clean(node.innerText), exact = node.getAttribute('datetime');
          cur += ` ${shown}${shown.includes(exact) ? '' : ` (${exact})`} `;
          return;
        }
        if (t === 'IMG') { if (clean(node.alt)) cur += ` (image: ${cut(clean(node.alt), 100)}) `; return; }
      }
      // A field already carries its label's text. Only keep links inside the label.
      if (t === 'LABEL' && node.control && kind(node.control) && node.control.getClientRects().length) {
        for (const el of node.querySelectorAll('a[href],' + FIELD)) visit(el, hidden);
        return;
      }
      if (cell) { if (clean(cur)) cur += ' | '; }
      else if (block) flush();
      const h = /^H([1-6])$/.exec(t);
      if (h) prefix = '#'.repeat(+h[1]) + ' '; else if (t === 'LI') prefix = '- ';
      for (const c of kids(node)) visit(c, hidden);
      if (block && !cell) { flush(); if (h || t === 'LI') prefix = ''; }
    };
    if (document.body) visit(document.body, false);
    flush();
    return { url: location.href, title: document.title, text: out.join('\n'), html: document.documentElement.outerHTML.length };
  }
  function find(target) {
    if (/^e\d+$/.test(target)) {
      const el = refs.get(target)?.deref();
      return el?.isConnected ? { el } : { error: `${target} is not on the page any more. Take a new snapshot.` };
    }
    const want = clean(target).toLowerCase(), all = [];
    for (const el of everything(document)) {
      const k = kind(el);
      if (k && el.getClientRects().length && getComputedStyle(el).visibility === 'visible') all.push([el, label(el).toLowerCase(), k]);
    }
    let hit = all.filter(a => a[1] === want);
    if (!hit.length) hit = all.filter(a => a[1].includes(want));
    if (!hit.length) return { error: `Nothing to use on this page is called "${target}".` };
    if (hit.length > 1) return { error: `"${target}" matches ${hit.length} things. Use one of: ${hit.slice(0, 8).map(h => describe(h[0], h[2], 80)).join(' ')}` };
    return { el: hit[0][0] };
  }
  function locate(target) {
    const { el, error } = find(target);
    if (error) return { error };
    const name = `${kind(el) || 'element'} ${quote(cut(label(el), 80))}`;
    if (el.disabled || el.getAttribute('aria-disabled') === 'true') return { error: `${name} is disabled.` };
    el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    // A link around just an image: the link's own box is only a line of text high, beside the image.
    const picture = !clean(el.innerText) && !el.matches(FIELD) ? [...el.querySelectorAll('img,svg')] : [];
    const r = [...picture, el].flatMap(e => [...e.getClientRects()]).find(r => r.width > 0 && r.height > 0);
    if (!r) return { error: `${name} is not visible.` };
    const x = r.x + r.width / 2, y = r.y + r.height / 2;
    const hit = el.getRootNode().elementFromPoint(x, y);
    let blocked = null;
    if (!hit) blocked = 'something outside the screen';
    else if (!el.contains(hit) && !hit.contains(el) && hit.closest('label')?.control !== el)
      blocked = hit.tagName.toLowerCase() + (hit.id ? '#' + hit.id : '') + ' ' + quote(cut(clean(hit.innerText), 60));
    return { ref: refOf(el), name, x, y, box: [r.x, r.y, r.width, r.height], blocked, secret: isSecret(el) };
  }
  function focusField(ref, text) {
    const el = find(ref).el;
    if (!el) return { error: 'The field disappeared. Take a new snapshot.' };
    if (!el.matches(FIELD) && !el.isContentEditable) return { error: `${ref} is not a field you can type in.` };
    if (el.readOnly) return { error: 'That field is read-only.' };
    if (el.tagName === 'SELECT') {
      const o = [...el.options].find(o => clean(o.text) === clean(text) || o.value === text);
      if (!o) return { error: `No option "${text}". Options: ${[...el.options].map(o => clean(o.text)).join(', ')}` };
      el.value = o.value;
    } else if (el.tagName === 'INPUT' && ['date', 'time', 'datetime-local', 'month', 'week', 'color', 'range'].includes(el.type)) {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(el, text);
      if (el.value !== text) return { error: `The ${el.type} field did not accept "${text}".` };
    } else if (el.tagName === 'INPUT' && ['checkbox', 'radio', 'file', 'submit', 'button', 'reset', 'image'].includes(el.type)) {
      return { error: `You cannot type in a ${el.type}.` };
    } else {
      el.focus();
      if (el.select) el.select(); else getSelection().selectAllChildren(el);
      return { typed: false };
    }
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
    return { typed: true };
  }
  const state = () => ({ ready: document.readyState, sig: document.getElementsByTagName('*').length + ':' + (document.body?.textContent.length || 0) + ':' + location.href });
  globalThis.__tr = { snapshot, locate, focusField, state, mask };
})();
