// Draws a replay as the frames of a short clip. Runs in tabreel's own blank page.
(() => {
  if (globalThis.__clip) return;
  const W = 960, PIC = 600, BAR = 92, H = PIC + BAR, SCALE = W / 1280;
  const FONT = 'system-ui, "Segoe UI", "DejaVu Sans", sans-serif';
  const NAMES = { open: 'Open', click: 'Click', type: 'Type', press: 'Press', scroll: 'Scroll', back: 'Go back', snapshot: 'Read page', expect: 'Check for', note: '' };
  const cv = document.createElement('canvas');
  cv.width = W; cv.height = H;
  const g = cv.getContext('2d', { willReadFrequently: true });
  let frames = [], credit = true;

  function lines(text, font, width, max) {
    g.font = font;
    const out = [];
    let cur = '';
    // Long addresses have no spaces, so words may also break in the middle.
    for (const word of text.split(/\s+/).flatMap(w => w.match(/.{1,40}/gu) || [])) {
      const next = cur ? cur + ' ' + word : word;
      if (g.measureText(next).width <= width || !cur) cur = next;
      else { out.push(cur); cur = word; }
    }
    if (cur) out.push(cur);
    if (out.length > max) { out.length = max; out[max - 1] += '…'; }
    return out;
  }
  const picture = async b64 => {
    const img = new Image();
    img.src = 'data:image/jpeg;base64,' + b64;
    try { await img.decode(); return img; } catch { return null; }
  };

  async function load(data) {
    credit = data.credit;
    frames = [];
    let from = [W / 2, PIC - 40];
    for (const [i, s] of data.steps.entries()) {
      const text = `${NAMES[s.action] ?? s.action} ${s.detail || ''}`.trim();
      const base = { n: data.first + i, of: data.total, text, error: s.error, note: s.action === 'note', blank: !s.url || s.url === 'about:blank' };
      const read = Math.min(4000, 1300 + text.length * 22);
      const before = s.before && await picture(s.before), after = s.after && await picture(s.after);
      if (before && s.target) {
        const box = s.target.map(v => v * SCALE), to = [box[0] + box[2] / 2, box[1] + box[3] / 2];
        for (let k = 1; k <= 6; k++) {
          const t = k / 6, e = t * t * (3 - 2 * t);
          frames.push({ ...base, error: null, img: before, at: [from[0] + (to[0] - from[0]) * e, from[1] + (to[1] - from[1]) * e], ms: 60 });
        }
        frames.push({ ...base, img: before, at: to, box, ms: s.error ? read + 1200 : 800 });
        from = to;
        if (!s.error) frames.push({ ...base, img: after, ms: read });
      } else frames.push({ ...base, img: after, ms: s.error ? read + 1200 : read });
    }
    if (frames.length) frames.at(-1).ms += 1200;
    return { width: W, height: H, ms: frames.map(f => f.ms) };
  }

  function draw(i) {
    const f = frames[i];
    g.fillStyle = '#1d211e'; g.fillRect(0, 0, W, PIC);
    g.textBaseline = 'middle';
    if (f.blank || !f.img) {
      const font = `600 34px ${FONT}`, ls = lines(f.text, font, W - 160, 6);
      g.fillStyle = '#e8ebe7'; g.textAlign = 'center';
      ls.forEach((l, k) => g.fillText(l, W / 2, PIC / 2 + (k - (ls.length - 1) / 2) * 46));
      g.textAlign = 'left';
    } else g.drawImage(f.img, 0, 0, W, PIC);
    if (f.box) {
      const [x, y, w, h] = f.box;
      g.strokeStyle = '#e8590c'; g.lineWidth = 3; g.strokeRect(x - 2, y - 2, w + 4, h + 4);
    }
    if (f.at) {
      g.save(); g.translate(f.at[0] - 3, f.at[1] - 2); g.scale(1.3, 1.3);
      const p = new Path2D('M3 2l15 9-7 1.5L7.5 19z');
      g.fillStyle = '#fff'; g.strokeStyle = '#111'; g.lineWidth = 1.5; g.lineJoin = 'round'; g.fill(p); g.stroke(p); g.restore();
    }
    g.fillStyle = '#141715'; g.fillRect(0, PIC, W, BAR);
    g.fillStyle = f.error ? '#ff8d84' : '#6fcfa2'; g.fillRect(0, PIC, W * f.n / f.of, 4);
    g.font = `600 16px ${FONT}`; g.fillText(`${f.n}/${f.of}`, 20, PIC + 48);
    const width = W - 84 - (credit ? 190 : 20);
    const text = (f.error ? 'Failed: ' : '') + (f.blank && f.note ? 'Note' : f.text);
    if (f.error) {
      g.font = `600 21px ${FONT}`; g.fillText(lines(text, g.font, width, 1)[0], 76, PIC + 34);
      const font = `400 17px ${FONT}`, l = lines(f.error, font, width, 1)[0];
      g.fillStyle = '#e8ebe7'; g.fillText(l, 76, PIC + 63);
    } else {
      const font = `${f.note ? 'italic 500' : '600'} 21px ${FONT}`, ls = lines(text, font, width, 2);
      g.fillStyle = '#e8ebe7';
      ls.forEach((l, k) => g.fillText(l, 76, PIC + 48 + (k - (ls.length - 1) / 2) * 28));
    }
    if (credit) {
      g.font = `400 14px ${FONT}`; g.fillStyle = '#9aa49c'; g.textAlign = 'right';
      g.fillText('Made with tabreel', W - 20, PIC + 48); g.textAlign = 'left';
    }
    const px = g.getImageData(0, 0, W, H).data, parts = [];
    for (let k = 0; k < px.length; k += 30000) parts.push(String.fromCharCode(...px.subarray(k, k + 30000)));
    return btoa(parts.join(''));
  }
  globalThis.__clip = { load, draw };
})();
