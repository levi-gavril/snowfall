// Snowfall website script.
//
// - Points the main download button at the right file for this computer.
// - Draws live snow in three depth layers. Snow settles on the page the way
//   the app's snow settles on your windows: on buttons, cards, screenshot
//   frames and on the letters of the headings.
// - A page thermometer switches between powder, wet snow, slush and rain.
// - Section reveals, a little parallax and a copy button.
//
// No network access, no storage, no cookies, no third-party code. With
// "reduce motion" turned on in the operating system nothing here animates.
(() => {
  'use strict';

  const RELEASE = 'https://github.com/levi-gavril/snowfall/releases/latest/download/';
  const root = document.documentElement;
  const reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)');

  setupDownloadButton();
  setupCopyButtons();
  if (reduceMotion.matches) return;

  const thermo = document.getElementById('thermo');
  if (thermo) thermo.hidden = false;
  const reveals = setupReveals();
  setupSpotlight();
  const parallax = setupParallax();
  const snow = setupSnow();

  const onMotionChange = (e) => {
    if (!e.matches) return;
    if (snow) snow.stop();
    if (thermo) thermo.hidden = true;
    reveals.flush();
    parallax.stop();
  };
  if (reduceMotion.addEventListener) reduceMotion.addEventListener('change', onMotionChange);
  else if (reduceMotion.addListener) reduceMotion.addListener(onMotionChange);

  // ------------------------------------------------------------ downloads

  function setupDownloadButton() {
    const btn = document.getElementById('primary-download');
    const label = document.getElementById('primary-label');
    const sub = document.getElementById('primary-sub');
    if (!btn || !label || !sub) return;
    const ua = navigator.userAgent || '';
    const touchMac = /Macintosh/.test(ua) && navigator.maxTouchPoints > 1; // iPad
    const mobile = touchMac || /Android|iPhone|iPad|iPod|Mobile/i.test(ua);
    if (mobile) {
      btn.href = '#download';
      label.textContent = 'Get Snowfall';
      sub.textContent = 'For Windows and macOS computers';
    } else if (/Mac OS X|Macintosh/.test(ua)) {
      btn.href = RELEASE + 'Snowfall-macOS.dmg';
      label.textContent = 'Download for macOS';
      sub.textContent = 'Snowfall-macOS.dmg · Apple Silicon & Intel';
    } else {
      const arm = () => {
        btn.href = RELEASE + 'Snowfall-arm64.exe';
        label.textContent = 'Download for Windows on ARM';
        sub.textContent = 'Snowfall-arm64.exe · runs instantly, no install';
      };
      if (/ARM64|aarch64/i.test(ua)) arm();
      else if (navigator.userAgentData && navigator.userAgentData.getHighEntropyValues) {
        navigator.userAgentData.getHighEntropyValues(['architecture'])
          .then((v) => { if (v && v.architecture === 'arm') arm(); })
          .catch(() => {});
      }
    }
  }

  function setupCopyButtons() {
    if (!navigator.clipboard || !window.isSecureContext) return;
    document.querySelectorAll('[data-copy]').forEach((button) => {
      const source = document.getElementById(button.dataset.copy);
      if (!source) return;
      button.hidden = false;
      let timer = 0;
      button.addEventListener('click', () => {
        navigator.clipboard.writeText(source.textContent.trim()).then(() => {
          button.textContent = 'Copied';
          clearTimeout(timer);
          timer = setTimeout(() => { button.textContent = 'Copy'; }, 1600);
        }, () => {});
      });
    });
  }

  // ------------------------------------------------------------ page motion

  function setupReveals() {
    const pending = [];
    if (!('IntersectionObserver' in window)) return { flush() {} };
    const io = new IntersectionObserver((entries) => {
      for (const e of entries) {
        if (!e.isIntersecting) continue;
        e.target.classList.remove('pending');
        io.unobserve(e.target);
      }
    }, { rootMargin: '0px 0px -6% 0px', threshold: 0.06 });
    const limit = window.innerHeight * 0.94;
    document.querySelectorAll('.reveal').forEach((el) => {
      if (el.getBoundingClientRect().top > limit) {
        el.classList.add('pending');
        pending.push(el);
        io.observe(el);
      }
    });
    return {
      flush() {
        io.disconnect();
        pending.forEach((el) => el.classList.remove('pending'));
      },
    };
  }

  // A soft light that follows the pointer across the feature cards.
  function setupSpotlight() {
    document.addEventListener('pointermove', (e) => {
      const card = e.target instanceof Element ? e.target.closest('.card, .feat') : null;
      if (!card) return;
      const r = card.getBoundingClientRect();
      card.style.setProperty('--mx', (e.clientX - r.left).toFixed(0) + 'px');
      card.style.setProperty('--my', (e.clientY - r.top).toFixed(0) + 'px');
    }, { passive: true });
  }

  // Elements with data-depth move against the scroll, relative to their section.
  function setupParallax() {
    const items = [...document.querySelectorAll('[data-depth]')].map((el) => ({
      el,
      depth: parseFloat(el.dataset.depth) || 0,
      anchor: el.closest('section') || document.body,
      y: 0,
    }));
    let queued = false;
    let active = true;
    function update() {
      queued = false;
      if (!active) return;
      const vh = window.innerHeight;
      for (const it of items) {
        const r = it.anchor.getBoundingClientRect();
        it.y = r.bottom < -300 || r.top > vh + 300 ? null : -r.top * it.depth;
      }
      for (const it of items) {
        if (it.y !== null) it.el.style.transform = 'translate3d(0,' + it.y.toFixed(1) + 'px,0)';
      }
    }
    const queue = () => { if (!queued) { queued = true; requestAnimationFrame(update); } };
    window.addEventListener('scroll', queue, { passive: true });
    window.addEventListener('resize', queue);
    update();
    return {
      stop() {
        active = false;
        items.forEach((it) => { it.el.style.transform = ''; });
      },
    };
  }

  // ------------------------------------------------------------ snow

  function setupSnow() {
    const front = document.getElementById('snow');
    const back = document.getElementById('sky');
    if (!front || !back || !front.getContext) return null;
    const fx = front.getContext('2d');
    const bx = back.getContext('2d');
    if (!fx || !bx) return null;
    root.classList.add('snowing');

    const TAU = Math.PI * 2;
    const clamp = (v, a, b) => (v < a ? a : v > b ? b : v);
    const smooth = (a, b, v) => { const k = clamp((v - a) / (b - a), 0, 1); return k * k * (3 - 2 * k); };
    const rand = (a, b) => a + Math.random() * (b - a);
    const hash = (n) => { const s = Math.sin(n * 127.1 + 311.7) * 43758.5453; return s - Math.floor(s); };

    const smallScreen = window.matchMedia('(max-width: 720px)').matches;
    let W = 0, H = 0, dpr = 1;
    let quality = smallScreen ? 0.6 : 1;
    let running = true;

    // ---------- weather
    let temp = -2;
    let P = weather();
    function weather() {
      const wet = smooth(-7, -1.5, temp);    // 0 dry powder … 1 wet and sticky
      const warm = smooth(-0.3, 3, temp);    // 0 frozen … 1 thawing
      return {
        wet,
        warm,
        rain: smooth(0.4, 3.4, temp),          // share of the flakes that fall as rain
        size: 0.75 + 0.6 * wet - 0.2 * warm,
        speed: 1 - 0.18 * wet,
        maxBox: (13 + 27 * wet) * (1 - 0.7 * warm),
        maxText: (0.07 + 0.07 * wet) * (1 - 0.7 * warm),
        repose: 1.25 + 2.4 * wet - 1.6 * warm,
        hold: 0.25 + 0.7 * wet * (1 - warm),   // how well the snow clings to an edge
        melt: temp > 2.5 ? 1.5 + (temp - 2.5) * 1.4 : temp > 0 ? temp * 0.35 : 0,
        blow: temp < -3 ? 1 - wet : 0,
      };
    }

    // ---------- sprites
    function sprite(size, core) {
      const c = document.createElement('canvas');
      c.width = c.height = size;
      const g = c.getContext('2d');
      const r = size / 2;
      const grad = g.createRadialGradient(r, r, 0, r, r, r);
      grad.addColorStop(0, 'rgba(255,255,255,1)');
      grad.addColorStop(core, 'rgba(255,255,255,0.9)');
      grad.addColorStop(Math.min(1, core + 0.3), 'rgba(235,244,255,0.3)');
      grad.addColorStop(1, 'rgba(235,244,255,0)');
      g.fillStyle = grad;
      g.fillRect(0, 0, size, size);
      return c;
    }
    function crystal(size) {
      const c = document.createElement('canvas');
      c.width = c.height = size;
      const g = c.getContext('2d');
      const r = size / 2;
      g.translate(r, r);
      g.strokeStyle = 'rgba(255,255,255,0.95)';
      g.lineCap = 'round';
      g.shadowColor = 'rgba(190,225,255,0.9)';
      g.shadowBlur = 5;
      for (let k = 0; k < 6; k++) {
        g.rotate(Math.PI / 3);
        g.lineWidth = 2.6;
        g.beginPath(); g.moveTo(0, 0); g.lineTo(0, -r * 0.8); g.stroke();
        g.lineWidth = 2;
        for (const [d, l] of [[0.36, 0.2], [0.58, 0.14]]) {
          g.beginPath();
          g.moveTo(0, -r * d); g.lineTo(r * l, -r * (d + l));
          g.moveTo(0, -r * d); g.lineTo(-r * l, -r * (d + l));
          g.stroke();
        }
      }
      return c;
    }
    const DOT = sprite(32, 0.5);
    const SOFT = sprite(64, 0.12);
    const CRYSTAL = crystal(72);

    // ---------- flakes in three depth layers
    // far: behind the page on the #sky canvas; mid: at the page, lands on it;
    // near: in front of the page, big and out of focus.
    const LAYERS = [
      { size: [0.45, 1.1], speed: [12, 24], alpha: [0.25, 0.55], scroll: 0.15 },
      { size: [0.9, 2.1], speed: [26, 46], alpha: [0.55, 0.9], scroll: 0.7 },
      { size: [2.6, 5], speed: [60, 95], alpha: [0.3, 0.6], scroll: 1.3 },
    ];
    const flakes = [[], [], []];
    function makeFlake(layer, anywhere) {
      const L = LAYERS[layer];
      return {
        layer,
        x: Math.random() * W,
        y: anywhere ? Math.random() * H : -10 - Math.random() * 60,
        r: rand(L.size[0], L.size[1]),
        speed: rand(L.speed[0], L.speed[1]),
        alpha: rand(L.alpha[0], L.alpha[1]),
        vx: 0,
        vy: 0,
        phase: Math.random() * TAU,
        sway: rand(6, 20),
        swayF: rand(0.5, 1.4),
        u: Math.random(),
        crystal: layer === 2 && Math.random() < 0.22,
        rot: Math.random() * TAU,
        spin: rand(-1, 1),
        lands: layer === 1 && Math.random() < 0.85,
      };
    }
    function targets() {
      const base = clamp((W * H) / 4300, 70, 380) * quality;
      const k = 1.25 - 0.35 * P.wet;
      return [Math.round(base * 0.5 * k), Math.round(base * 0.44 * k), Math.round(4 + base * 0.05)];
    }

    // ---------- stars behind everything
    let starTile = null;
    const twinklers = [];
    function buildStars() {
      starTile = document.createElement('canvas');
      starTile.width = W;
      starTile.height = H;
      const g = starTile.getContext('2d');
      const n = Math.round((W * H) / 5200);
      for (let i = 0; i < n; i++) {
        g.globalAlpha = rand(0.12, 0.55);
        g.fillStyle = Math.random() < 0.2 ? '#cfe0ff' : '#ffffff';
        g.fillRect(Math.random() * W, Math.random() * H, Math.random() < 0.85 ? 1 : 1.6, Math.random() < 0.85 ? 1 : 1.6);
      }
      twinklers.length = 0;
      for (let i = 0; i < Math.round(n / 9); i++) {
        twinklers.push({ x: Math.random() * W, y: Math.random() * H, r: rand(0.6, 1.4), p: Math.random() * TAU, f: rand(0.6, 1.8) });
      }
    }

    // ---------- ledges: everything that collects snow
    const CELL = 4;
    const TCELL = 2;
    let ledges = [];
    let words = [];
    const meter = document.createElement('canvas').getContext('2d');

    // Wrap every word of a .ledge-text heading in a span so each word can
    // carry its own little pile.
    function splitWords() {
      document.querySelectorAll('.ledge-text').forEach((host) => {
        if (host.dataset.split) return;
        host.dataset.split = '1';
        const walker = document.createTreeWalker(host, NodeFilter.SHOW_TEXT);
        const nodes = [];
        while (walker.nextNode()) nodes.push(walker.currentNode);
        for (const node of nodes) {
          const parts = node.textContent.split(/(\s+)/);
          const frag = document.createDocumentFragment();
          for (const part of parts) {
            if (!part) continue;
            if (/^\s+$/.test(part)) frag.appendChild(document.createTextNode(part));
            else {
              const s = document.createElement('span');
              s.className = 'w';
              s.textContent = part;
              frag.appendChild(s);
            }
          }
          node.parentNode.replaceChild(frag, node);
        }
      });
    }

    // For every word, find how far below the top of its box the ink of each
    // letter starts, so snow rests on the letters themselves.
    function measureWords() {
      words = [];
      document.querySelectorAll('.ledge-text .w').forEach((el) => {
        const rect = el.getBoundingClientRect();
        if (!rect.width) return;
        const cs = getComputedStyle(el);
        const fs = parseFloat(cs.fontSize) || 16;
        meter.font = cs.fontStyle + ' ' + cs.fontWeight + ' ' + cs.fontSize + ' ' + cs.fontFamily;
        const text = el.textContent;
        const whole = meter.measureText(text);
        const asc = whole.fontBoundingBoxAscent || fs * 0.95;
        const desc = whole.fontBoundingBoxDescent || fs * 0.25;
        const boxAsc = rect.height * (asc / (asc + desc));
        const n = Math.max(2, Math.ceil(rect.width / TCELL));
        const cw = rect.width / n;
        const sx = rect.width / (whole.width || rect.width);
        // -1 marks the gaps between letters, where snow falls through.
        const off = new Float32Array(n).fill(-1);
        const italic = /italic|oblique/.test(cs.fontStyle);
        let x = 0;
        for (let i = 0; i < text.length; i++) {
          const x1 = meter.measureText(text.slice(0, i + 1)).width;
          const m = meter.measureText(text[i]);
          const inkAsc = m.actualBoundingBoxAscent || 0;
          // The top of a slanted letter sits to the right of its box.
          const lean = italic ? inkAsc * 0.17 : 0;
          const inkLeft = x - (m.actualBoundingBoxLeft || 0) + lean;
          const inkRight = x + (m.actualBoundingBoxRight || x1 - x);
          // Canvas cannot apply the soft axis, so sink the snow a touch onto the glyph.
          const depth = Math.max(0, boxAsc - inkAsc * (rect.height / (asc + desc)) + fs * 0.03);
          const a = clamp(Math.floor((inkLeft * sx) / cw + 0.5), 0, n - 1);
          const b = clamp(Math.ceil((inkRight * sx) / cw - 0.5), 0, n - 1);
          for (let c = a; c <= b; c++) off[c] = off[c] < 0 ? depth : Math.min(off[c], depth);
          x = x1;
        }
        // Hairline gaps between touching letters still hold snow.
        for (let c = 1; c < n - 1; c++) {
          if (off[c] < 0 && off[c - 1] >= 0 && off[c + 1] >= 0) off[c] = Math.max(off[c - 1], off[c + 1]);
        }
        words.push({ el, n, off, fs });
      });
    }

    function resample(old, n) {
      const out = new Float32Array(n);
      if (!old) return out;
      for (let i = 0; i < n; i++) out[i] = old[Math.min(old.length - 1, Math.floor((i * old.length) / n))];
      return out;
    }

    function makeLedge(el, kind, n, off, fs, old) {
      const l = {
        el, kind, n, off, fs,
        host: el.closest('.reveal'),
        h: resample(old && old.h, n),
        w: resample(old && old.w, n),
        ice: resample(old && old.ice, n),
        icicles: old ? old.icicles : [],
        ripples: old ? old.ripples : [],
        drip: [0, 0],
        fade: old ? old.fade : 0,
        top: 0, left: 0, width: 0, height: 0, prevTop: 0, visible: false, seen: false,
        seed: Math.random() * 1000,
        segs: [],
      };
      // Runs of solid cells: one for a box, one per letter group for text.
      let start = -1;
      for (let i = 0; i <= n; i++) {
        const solid = i < n && off[i] >= 0;
        if (solid && start < 0) start = i;
        if (!solid && start >= 0) { l.segs.push([start, i - 1]); start = -1; }
      }
      l.shed = l.segs.map(() => [0, 0]);
      if (!old) prefill(l);
      return l;
    }

    // Start with some snow already lying around, more in the hero.
    function prefill(l) {
      const inHero = !!l.el.closest('.hero');
      const max = l.kind === 'text' ? l.fs * P.maxText : Math.min(P.maxBox, 30);
      const amount = l.kind === 'text' ? 0.55 : inHero ? 0.6 : 0.4;
      for (let i = 0; i < l.n; i++) {
        const u = i / (l.n - 1);
        const taper = l.kind === 'text' ? 1 : Math.min(1, u * 7, (1 - u) * 7);
        const noise = 0.62 + 0.24 * Math.sin(u * 9 + l.seed) + 0.14 * Math.sin(u * 23 + l.seed * 2);
        l.h[i] = l.off[i] < 0 ? 0 : Math.max(0, max * amount * noise * taper);
      }
    }

    function collectLedges() {
      const prev = new Map(ledges.map((l) => [l.el, l]));
      const out = [];
      document.querySelectorAll('.ledge').forEach((el) => {
        const rect = el.getBoundingClientRect();
        if (!rect.width || !rect.height) return;
        const n = Math.max(2, Math.ceil(rect.width / CELL));
        const cs = getComputedStyle(el);
        const rl = Math.min(parseFloat(cs.borderTopLeftRadius) || 0, rect.width / 2);
        const rr = Math.min(parseFloat(cs.borderTopRightRadius) || 0, rect.width / 2);
        const off = new Float32Array(n);
        for (let i = 0; i < n; i++) {
          const x = ((i + 0.5) * rect.width) / n;
          if (x < rl) off[i] = rl - Math.sqrt(Math.max(0, rl * rl - (rl - x) * (rl - x)));
          else if (x > rect.width - rr) {
            const d = x - (rect.width - rr);
            off[i] = rr - Math.sqrt(Math.max(0, rr * rr - d * d));
          }
        }
        out.push(makeLedge(el, 'box', n, off, 16, prev.get(el)));
      });
      for (const w of words) out.push(makeLedge(w.el, 'text', w.n, w.off, w.fs, prev.get(w.el)));
      ledges = out;
    }

    // ---------- loose bits: shed snow, clumps, drops, splashes, spindrift
    const bits = [];
    function addBit(type, x, y, vx, vy, r) {
      if (bits.length > 420) return;
      bits.push({ type, x, y, vx, vy, r, age: 0 });
    }

    // ---------- pointer
    const mouse = { x: -1e4, y: -1e4, vx: 0, vy: 0, t: 0 };
    window.addEventListener('pointermove', (e) => {
      const now = performance.now();
      const gap = now - mouse.t;
      if (mouse.t && gap < 120) {
        const s = 1000 / Math.max(8, gap);
        mouse.vx = mouse.vx * 0.4 + (e.clientX - mouse.x) * s * 0.6;
        mouse.vy = mouse.vy * 0.4 + (e.clientY - mouse.y) * s * 0.6;
      } else {
        mouse.vx = 0;
        mouse.vy = 0;
      }
      mouse.x = e.clientX;
      mouse.y = e.clientY;
      mouse.t = now;
    }, { passive: true });
    document.addEventListener('pointerleave', () => { mouse.x = -1e4; mouse.y = -1e4; });

    // Touching a snowy button shakes its snow off.
    function shake(el) {
      const l = ledges.find((x) => x.el === el);
      if (!l || !l.visible) return;
      const cw = l.width / l.n;
      let made = 0;
      for (let i = 0; i < l.n; i++) {
        if (l.h[i] < 0.6) continue;
        if (made < 60 && i % 2 === 0) {
          const x = l.left + (i + 0.5) * cw;
          addBit('snow', x, l.top + l.off[i] - l.h[i] * 0.5, rand(-50, 50), rand(-120, -20), clamp(l.h[i] * 0.35, 0.8, 2.6));
          made++;
        }
        l.h[i] = 0;
      }
    }
    document.querySelectorAll('.button.ledge').forEach((el) => {
      el.addEventListener('pointerenter', (e) => { if (e.pointerType === 'mouse') shake(el); });
      el.addEventListener('pointerdown', () => shake(el));
    });

    // ---------- the page thermometer
    const input = document.getElementById('temp');
    const output = document.getElementById('temp-out');
    function describe(v) {
      if (v <= -3) return 'dry powder';
      if (v <= 0) return 'wet, sticky snow';
      if (v <= 2.5) return 'slush';
      return 'rain, the snow melts';
    }
    function setTemp(v) {
      temp = v;
      P = weather();
      const num = v === 0 ? '0' : (v < 0 ? '−' : '+') + Math.abs(v).toString();
      const text = num + ' °C · ' + describe(v);
      if (output) output.textContent = text;
      if (input) input.setAttribute('aria-valuetext', text);
    }
    if (input) {
      input.addEventListener('input', () => setTemp(parseFloat(input.value)));
      setTemp(parseFloat(input.value) || -2);
    }

    // ---------- sizing
    function resize() {
      W = window.innerWidth;
      H = window.innerHeight;
      dpr = Math.min(window.devicePixelRatio || 1, quality < 0.7 ? 1.25 : 2);
      front.width = Math.round(W * dpr);
      front.height = Math.round(H * dpr);
      back.width = W;
      back.height = H;
      buildStars();
    }
    let resizeTimer = 0;
    window.addEventListener('resize', () => {
      clearTimeout(resizeTimer);
      resizeTimer = setTimeout(() => {
        resize();
        measureWords();
        collectLedges();
      }, 150);
    });

    resize();
    for (let layer = 0; layer < 3; layer++) {
      const n = targets()[layer];
      for (let i = 0; i < n; i++) flakes[layer].push(makeFlake(layer, true));
    }
    splitWords();
    measureWords();
    collectLedges();
    const remeasure = () => { measureWords(); collectLedges(); };
    if (document.fonts) {
      if (document.fonts.ready) document.fonts.ready.then(remeasure);
      if (document.fonts.addEventListener) document.fonts.addEventListener('loadingdone', remeasure);
    }
    // Late images change the layout; refresh once everything has loaded.
    window.addEventListener('load', remeasure);

    // ---------- simulation
    let wind = 0;
    let gust = 0;
    let gustTarget = 0;
    let t = 0;
    let lastScroll = window.scrollY;
    let slow = 0;
    let avg = 1 / 60;

    // Piles never grow tall enough to bury the content above them.
    function maxFor(l) {
      if (l.kind === 'text') return l.fs * P.maxText;
      return Math.min(P.maxBox, Math.max(8, l.height * 0.5), 30);
    }

    function stepLedge(l, dt) {
      const { h, w, ice, n, off } = l;
      const max = maxFor(l);
      const rep = Math.max(0.5, l.kind === 'text' ? P.repose * 0.75 : P.repose);
      let total = 0;

      // Settle at the angle of repose.
      for (let pass = 0; pass < 2; pass++) {
        for (let i = 0; i < n - 1; i++) {
          if (off[i] < 0 || off[i + 1] < 0) continue;
          const d = (off[i + 1] - h[i + 1]) - (off[i] - h[i]);
          if (d > rep && h[i] > 0) {
            const m = Math.min(h[i], (d - rep) * 0.3);
            h[i] -= m; h[i + 1] += m;
          } else if (-d > rep && h[i + 1] > 0) {
            const m = Math.min(h[i + 1], (-d - rep) * 0.3);
            h[i + 1] -= m; h[i] += m;
          }
        }
      }

      // Too much snow sags; cold powder slowly settles.
      const sag = Math.min(1, dt * 1.4);
      for (let i = 0; i < n; i++) {
        if (h[i] > max) h[i] -= (h[i] - max) * sag;
        if (P.blow > 0) h[i] *= 1 - 0.004 * dt;
      }

      // Powder drifts downwind and blows off the crests.
      if (P.blow > 0 && Math.abs(wind) > 5) {
        const k = Math.min(0.5, P.blow * Math.min(1, Math.abs(wind) / 30) * dt * 0.9);
        if (wind > 0) for (let i = n - 1; i > 0; i--) { const m = h[i - 1] * k * 0.3; h[i - 1] -= m; h[i] += m; }
        else for (let i = 0; i < n - 1; i++) { const m = h[i + 1] * k * 0.3; h[i + 1] -= m; h[i] += m; }
        if (l.segs.length > 1) for (let i = 0; i < n; i++) if (off[i] < 0) h[i] = 0;
        if (Math.random() < k * n * 0.04) {
          const i = (Math.random() * n) | 0;
          if (h[i] > 2) {
            const cw = l.width / n;
            addBit('spin', l.left + (i + 0.5) * cw, l.top + off[i] - h[i], wind * 2.2, rand(-40, -10), rand(0.5, 1.1));
          }
        }
      }

      // Melting turns snow into water; water drains, freezes or evaporates.
      if (P.melt > 0) {
        for (let i = 0; i < n; i++) {
          if (h[i] <= 0) continue;
          const m = Math.min(h[i], P.melt * dt * (0.6 + 0.8 * hash(i + l.seed)));
          h[i] -= m;
          if (l.kind === 'box') w[i] += m * 0.3;
          else if (Math.random() < m * 0.25) addBit('drop', l.left + (i + 0.5) * (l.width / n), l.top + off[i], 0, 20, rand(1, 1.6));
        }
      }
      if (l.kind === 'box') {
        let wet = 0;
        for (let i = 0; i < n; i++) {
          if (temp < 0 && w[i] > 0) { const m = Math.min(w[i], dt * 0.6); w[i] -= m; ice[i] = Math.min(3, ice[i] + m); }
          if (temp > 0.5 && ice[i] > 0) { const m = Math.min(ice[i], dt * 0.25 * temp); ice[i] -= m; w[i] += m; }
          w[i] = Math.max(0, w[i] - dt * 0.03);
          if (w[i] > 3) w[i] = 3;
          wet += w[i];
        }
        if (wet > 0.01) {
          // Water levels out and runs towards the ends.
          for (let i = 0; i < n - 1; i++) {
            const d = (off[i] - w[i]) - (off[i + 1] - w[i + 1]);
            const m = clamp(-d * 0.2, -w[i + 1], w[i]);
            w[i] -= m; w[i + 1] += m;
          }
          for (let e = 0; e < 2; e++) {
            const i = e === 0 ? 0 : n - 1;
            const m = Math.min(w[i], w[i] * dt * 2.5 + dt * 0.05);
            w[i] -= m;
            l.drip[e] += m;
            if (l.drip[e] > 0.9) {
              l.drip[e] = 0;
              const x = e === 0 ? l.left + 1 : l.left + l.width - 1;
              addBit('drop', x, l.top + off[i] + 2, 0, rand(10, 40), rand(1.1, 1.8));
              if (temp <= 0.5) grow(l, e === 0 ? 2 : l.width - 2, 0.8);
            }
          }
        }
        // Icicles grow in the cold where there is ice, and melt in the warm.
        for (const c of l.icicles) {
          if (temp < 0) {
            const i = clamp(Math.floor((c.x / l.width) * n), 0, n - 1);
            if (ice[i] > 0.2 || w[i] > 0.05) c.len = Math.min(c.max, c.len + dt * 2.2);
          } else if (temp > 0.5 && c.len > 0) {
            const m = Math.min(c.len, dt * (0.8 + temp * 0.4));
            c.len -= m;
            c.dripAcc = (c.dripAcc || 0) + m;
            if (c.dripAcc > 1.5) { c.dripAcc = 0; addBit('drop', l.left + c.x, l.top + c.len + 2, 0, 30, 1.2); }
          }
        }
        if (temp < 0 && Math.random() < dt * 0.4) {
          const i = (Math.random() * n) | 0;
          if (ice[i] > 0.4) grow(l, ((i + 0.5) * l.width) / n, 0.5);
        }
      }

      // Snow creeps over the edges: powder pours, wet snow clings and
      // builds a lip that breaks off in clumps.
      const cw = l.width / n;
      for (let sg = 0; sg < l.segs.length; sg++) for (let e = 0; e < 2; e++) {
        const i = l.segs[sg][e];
        const dir = e === 0 ? -1 : 1;
        const steep = off[i] > 3 || l.kind === 'text';
        const rate = (steep ? 1.6 : 0.9) * (1 - P.hold) + 0.04;
        const m = Math.min(h[i], h[i] * rate * dt);
        h[i] -= m;
        l.shed[sg][e] += m;
        if (l.shed[sg][e] > 1.4) {
          l.shed[sg][e] = 0;
          const x = l.left + (e === 0 ? i : i + 1) * cw;
          addBit('snow', x + dir * 2, l.top + off[i] - 1, dir * rand(5, 25), rand(0, 30), rand(0.7, 1.5));
        }
        if (l.kind === 'box' && P.wet > 0.6 && P.warm < 0.6 && h[i] > max * 0.55 && Math.random() < dt * 0.06) {
          let taken = 0;
          const k = Math.min(n, 6);
          for (let j = 0; j < k; j++) {
            const c = e === 0 ? j : n - 1 - j;
            const m2 = h[c] * (0.65 - j * 0.08);
            h[c] -= m2;
            taken += m2;
          }
          const r = clamp(Math.sqrt((taken * cw) / Math.PI) * 0.9, 2.5, 9);
          addBit('clump', (e === 0 ? l.left : l.left + l.width) + dir * r * 0.6, l.top + off[i] - r, dir * rand(10, 40), rand(-10, 20), r);
        }
      }

      for (let i = 0; i < n; i++) { if (h[i] < 0) h[i] = 0; total += h[i]; }
      l.total = total;
    }

    function grow(l, x, chance) {
      if (l.icicles.length > Math.max(2, l.width / 40) || Math.random() > chance) return;
      if (l.icicles.some((c) => Math.abs(c.x - x) < 12)) return;
      l.icicles.push({ x, len: 0, max: Math.min(rand(7, 22), l.height * 0.35) });
    }

    function readLedges() {
      for (const l of ledges) {
        const r = l.el.getBoundingClientRect();
        l.prevTop = l.seen ? l.top : r.top;
        l.top = r.top;
        l.left = r.left;
        l.width = r.width;
        l.height = r.height;
        l.seen = true;
        const hidden = l.host && l.host.classList.contains('pending');
        l.visible = !hidden && r.width > 0 && r.bottom > -80 && r.top < H + 80;
        if (hidden) l.fade = 0;
      }
    }

    function land(l, i, x, y, amount, rain) {
      if (rain) {
        if (l.kind === 'box') {
          l.w[i] += 0.05;
          if (l.ripples.length < 8) l.ripples.push({ x: x - l.left, age: 0 });
        }
        l.h[i] = Math.max(0, l.h[i] - 0.25);
        for (let k = 0; k < 2; k++) addBit('splash', x, y - 1, rand(-40, 40), rand(-90, -40), rand(0.6, 1));
        return;
      }
      if (l.h[i] > maxFor(l) * 1.1) return;
      const cw = l.width / l.n;
      const d = (amount * 2.2) / Math.max(1.5, cw);
      l.h[i] += d;
      if (i > 0 && l.off[i - 1] >= 0) l.h[i - 1] += d * 0.45;
      if (i < l.n - 1 && l.off[i + 1] >= 0) l.h[i + 1] += d * 0.45;
    }

    // Did something falling from (px, py) to (x, y) hit a pile this frame?
    function hit(px, py, x, y) {
      for (const l of ledges) {
        if (!l.visible || x < l.left || x >= l.left + l.width) continue;
        const i = Math.min(l.n - 1, ((x - l.left) / (l.width / l.n)) | 0);
        if (l.off[i] < 0) continue;
        const surf = l.top + l.off[i] - l.ice[i] - l.w[i] - l.h[i];
        const before = surf + (l.prevTop - l.top);
        if (py <= before + 0.5 && y >= surf) return { l, i, surf };
      }
      return null;
    }

    function stepFlakes(dt, scrolled) {
      const want = targets();
      const powder = P.blow > 0 ? 1.7 : 1;
      for (let layer = 0; layer < 3; layer++) {
        const list = flakes[layer];
        const L = LAYERS[layer];
        while (list.length < want[layer]) list.push(makeFlake(layer, false));
        for (let k = list.length - 1; k >= 0; k--) {
          const f = list[k];
          const rain = f.u < P.rain;
          if (scrolled) f.y -= scrolled * L.scroll;
          const depthWind = wind * (0.35 + 0.3 * layer) * powder;
          const swayX = rain ? 0 : Math.cos(t * f.swayF + f.phase) * f.sway * (1 + P.blow);
          const tx = depthWind + swayX;
          const ty = rain ? f.speed * 7 + 220 : f.speed * P.speed * (0.7 + 0.5 * P.size);
          f.vx += (tx - f.vx) * Math.min(1, dt * 2.5);
          f.vy += (ty - f.vy) * Math.min(1, dt * 3);
          if (layer > 0 && mouse.t) {
            const dx = f.x - mouse.x;
            const dy = f.y - mouse.y;
            const d2 = dx * dx + dy * dy;
            if (d2 < 10000 && d2 > 1) {
              const d = Math.sqrt(d2);
              const s = (1 - d / 100) * (1 - d / 100);
              const speed = Math.min(1600, Math.hypot(mouse.vx, mouse.vy));
              f.vx += ((dx / d) * (40 + speed * 0.35) + mouse.vx * 0.3 - (dy / d) * speed * 0.15) * s * dt * 6;
              f.vy += ((dy / d) * (30 + speed * 0.25) + mouse.vy * 0.3 + (dx / d) * speed * 0.15) * s * dt * 6;
            }
          }
          const px = f.x;
          const py = f.y;
          f.x += f.vx * dt;
          f.y += f.vy * dt;
          f.rot += f.spin * dt;
          if (f.lands && f.y > 0) {
            const got = hit(px, py, f.x, f.y);
            if (got) {
              land(got.l, got.i, f.x, got.surf, f.r * P.size, rain);
              list[k] = list[list.length - 1];
              list.pop();
              continue;
            }
          }
          if (f.y > H + 30 || f.y < -90 || f.x < -60 || f.x > W + 60) {
            if (list.length > want[layer]) { list[k] = list[list.length - 1]; list.pop(); continue; }
            if (f.y < -90) { f.y += H + 100; } else if (f.y > H + 30 && scrolled < 0) { f.y -= H + 100; } else {
              f.y = -10 - Math.random() * 40;
              f.x = Math.random() * W;
            }
            if (f.x < -60) f.x += W + 100;
            else if (f.x > W + 60) f.x -= W + 100;
            f.u = Math.random();
          }
        }
      }
    }

    function stepBits(dt, scrolled) {
      for (let k = bits.length - 1; k >= 0; k--) {
        const b = bits[k];
        b.age += dt;
        b.y -= scrolled;
        const px = b.x;
        const py = b.y;
        if (b.type === 'spin') {
          b.vx += (wind * 2 - b.vx) * dt;
          b.vy += 40 * dt;
        } else if (b.type === 'snow') {
          b.vy = Math.min(160, b.vy + 520 * dt);
          b.vx *= 1 - dt * 1.5;
          b.vx += wind * 0.6 * dt;
        } else {
          b.vy += 900 * dt;
        }
        b.x += b.vx * dt;
        b.y += b.vy * dt;
        let dead = b.y > H + 20 || b.x < -40 || b.x > W + 40 || (b.type === 'spin' && b.age > 1.6) || (b.type === 'splash' && b.age > 0.45);
        if (!dead && b.vy > 0 && (b.type === 'clump' || b.type === 'drop' || b.type === 'snow') && b.age > 0.05) {
          const got = hit(px, py, b.x, b.y);
          if (got) {
            if (b.type === 'drop') land(got.l, got.i, b.x, got.surf, 0, true);
            else if (b.type === 'clump') {
              land(got.l, got.i, b.x, got.surf, b.r * 1.6, false);
              for (let s = 0; s < 4; s++) addBit('snow', b.x, got.surf - 2, rand(-60, 60), rand(-90, -30), rand(0.7, 1.4));
            } else land(got.l, got.i, b.x, got.surf, b.r * 0.8, false);
            dead = true;
          }
        }
        if (dead) { bits[k] = bits[bits.length - 1]; bits.pop(); }
      }
    }

    // The pointer pushes snow off the piles it sweeps through.
    function sweep() {
      const speed = Math.hypot(mouse.vx, mouse.vy);
      if (speed < 260 || !mouse.t) return;
      for (const l of ledges) {
        if (!l.visible || mouse.x < l.left - 6 || mouse.x > l.left + l.width + 6) continue;
        const cw = l.width / l.n;
        const c = clamp(((mouse.x - l.left) / cw) | 0, 0, l.n - 1);
        if (l.off[c] < 0) continue;
        const surf = l.top + l.off[c] - l.h[c];
        if (mouse.y < surf - 10 || mouse.y > l.top + l.off[c] + 6) continue;
        const reach = Math.ceil(10 / cw);
        for (let i = Math.max(0, c - reach); i <= Math.min(l.n - 1, c + reach); i++) {
          if (l.h[i] < 0.5) continue;
          const m = l.h[i] * 0.55;
          l.h[i] -= m;
          if (Math.random() < 0.5) {
            addBit('snow', l.left + (i + 0.5) * cw, l.top + l.off[i] - l.h[i] - 1,
              mouse.vx * rand(0.15, 0.35), Math.min(-30, mouse.vy * 0.2) - rand(20, 80), clamp(m * 0.4, 0.7, 2));
          }
        }
      }
    }

    // ---------- drawing
    const pileTop = 'rgba(255,255,255,0.98)';
    function snowColours() {
      // From bright powder through cool wet snow to grey-blue slush.
      const s = P.warm;
      const r = Math.round(255 - 70 * s);
      const g = Math.round(255 - 55 * s);
      const b = Math.round(255 - 30 * s);
      const r2 = Math.round(214 - 50 * s + 6 * P.wet);
      const g2 = Math.round(228 - 40 * s);
      return { hi: 'rgba(' + r + ',' + g + ',' + b + ',' + (0.97 - 0.12 * s) + ')', lo: 'rgba(' + r2 + ',' + g2 + ',250,' + (0.94 - 0.12 * s) + ')' };
    }

    function drawLedge(l, colours) {
      const { n, h, w, ice, off } = l;
      const cw = l.width / n;
      const x0 = l.left;
      const top = l.top;
      const alpha = l.fade;
      if (alpha <= 0.01) return;
      fx.globalAlpha = alpha;

      // Ice and water lie under the snow.
      if (l.kind === 'box') {
        let anyIce = false;
        let anyWater = false;
        for (let i = 0; i < n; i++) { if (ice[i] > 0.05) anyIce = true; if (w[i] > 0.05) anyWater = true; }
        if (anyIce) band(l, (i) => top + off[i], (i) => top + off[i] - ice[i], 'rgba(205,235,255,0.6)', 'rgba(255,255,255,0.85)');
        if (anyWater) {
          band(l, (i) => top + off[i] - ice[i], (i) => top + off[i] - ice[i] - Math.min(3, w[i] * 1.6), 'rgba(110,175,255,0.6)', 'rgba(215,238,255,0.9)');
        }
        if (l.icicles.length) {
          fx.beginPath();
          for (const c of l.icicles) {
            if (c.len < 0.6) continue;
            const i = clamp(Math.floor((c.x / l.width) * n), 0, n - 1);
            const y = top + off[i];
            const half = 1.2 + c.len * 0.14;
            fx.moveTo(x0 + c.x - half, y);
            fx.lineTo(x0 + c.x + half, y);
            fx.lineTo(x0 + c.x + 0.3, y + c.len);
            fx.lineTo(x0 + c.x - 0.3, y + c.len);
            fx.closePath();
          }
          fx.fillStyle = 'rgba(220,242,255,0.85)';
          fx.fill();
        }
        if (l.ripples.length) {
          fx.strokeStyle = 'rgba(225,242,255,0.7)';
          fx.lineWidth = 1;
          for (let k = l.ripples.length - 1; k >= 0; k--) {
            const rp = l.ripples[k];
            const i = clamp(Math.floor((rp.x / l.width) * n), 0, n - 1);
            const y = top + off[i] - ice[i] - Math.min(3, w[i] * 1.6);
            const rad = 2 + rp.age * 26;
            fx.globalAlpha = alpha * Math.max(0, 1 - rp.age / 0.6);
            fx.beginPath();
            fx.ellipse(x0 + rp.x, y, rad, rad * 0.22, 0, 0, TAU);
            fx.stroke();
          }
          fx.globalAlpha = alpha;
        }
      }

      if (l.total < 0.4) return;
      const base = (i) => top + off[i] - (l.kind === 'box' ? ice[i] + Math.min(3, w[i] * 1.6) : 0);
      const path = new Path2D();
      const lipK = l.kind === 'box' && P.wet > 0.5 ? (P.wet - 0.5) * 2 * (1 - P.warm) : 0;
      for (const [a, b] of l.segs) {
        let sum = 0;
        for (let i = a; i <= b; i++) sum += h[i];
        if (sum < 0.3) continue;
        const firstX = x0 + a * cw;
        const lastX = x0 + (b + 1) * cw;
        path.moveTo(firstX, base(a) + 0.5);
        let px = firstX;
        let py = base(a) - h[a];
        path.lineTo(px, py);
        for (let i = a; i <= b; i++) {
          const x = x0 + (i + 0.5) * cw;
          const y = base(i) - h[i];
          path.quadraticCurveTo(px, py, (px + x) / 2, (py + y) / 2);
          px = x;
          py = y;
        }
        path.lineTo(lastX, base(b) - h[b]);
        // Wet snow builds a cornice that overhangs the edge.
        const lipR = Math.min(12, h[b] * 0.5) * lipK;
        if (lipR > 1) {
          const yb = base(b);
          path.quadraticCurveTo(lastX + lipR, yb - h[b] * 0.9, lastX + lipR * 0.9, yb - h[b] * 0.25);
          path.quadraticCurveTo(lastX + lipR * 0.3, yb + 1, lastX - 1, yb + 0.5);
        } else {
          path.lineTo(lastX, base(b) + 0.5);
        }
        for (let i = b; i >= a; i--) path.lineTo(x0 + (i + 0.5) * cw, base(i) + 0.5);
        const lipL = Math.min(12, h[a] * 0.5) * lipK;
        if (lipL > 1) {
          const yb = base(a);
          path.lineTo(firstX + 1, yb + 0.5);
          path.quadraticCurveTo(firstX - lipL * 0.3, yb + 1, firstX - lipL * 0.9, yb - h[a] * 0.25);
          path.quadraticCurveTo(firstX - lipL, yb - h[a] * 0.9, firstX, base(a) - h[a]);
        }
        path.closePath();
      }

      const maxH = maxFor(l);
      if (l.kind === 'box') {
        fx.save();
        fx.translate(0, 1.6);
        fx.fillStyle = 'rgba(8,14,50,0.28)';
        fx.fill(path);
        fx.restore();
      }
      const g = fx.createLinearGradient(0, top - maxH, 0, top + (l.kind === 'box' ? 2 : l.fs * 0.3));
      g.addColorStop(0, pileTop);
      g.addColorStop(0.55, colours.hi);
      g.addColorStop(1, colours.lo);
      fx.fillStyle = g;
      fx.fill(path);

      // Glints on cold snow.
      if (P.warm < 0.5) {
        fx.fillStyle = '#ffffff';
        const step = l.kind === 'text' ? 5 : 9;
        for (let i = 2; i < n - 2; i += step) {
          if (h[i] < 2) continue;
          const s = hash(i * 7.3 + l.seed);
          if (s > 0.22) continue;
          const tw = Math.sin(t * (1.5 + s * 6) + s * 40);
          if (tw < 0.82) continue;
          const a = (tw - 0.82) / 0.18;
          const x = x0 + (i + 0.5) * cw;
          const y = base(i) - h[i] + 1.2;
          fx.globalAlpha = alpha * a;
          fx.fillRect(x - 0.6, y - 2.2, 1.2, 4.4);
          fx.fillRect(x - 2.2, y - 0.6, 4.4, 1.2);
        }
        fx.globalAlpha = alpha;
      }
    }

    function band(l, lower, upper, fill, edge) {
      const cw = l.width / l.n;
      fx.beginPath();
      fx.moveTo(l.left, lower(0));
      for (let i = 0; i < l.n; i++) fx.lineTo(l.left + (i + 0.5) * cw, upper(i));
      fx.lineTo(l.left + l.width, upper(l.n - 1));
      fx.lineTo(l.left + l.width, lower(l.n - 1));
      for (let i = l.n - 1; i >= 0; i--) fx.lineTo(l.left + (i + 0.5) * cw, lower(i));
      fx.closePath();
      fx.fillStyle = fill;
      fx.fill();
      fx.beginPath();
      for (let i = 0; i < l.n; i++) {
        const x = l.left + (i + 0.5) * cw;
        if (i === 0) fx.moveTo(x, upper(i)); else fx.lineTo(x, upper(i));
      }
      fx.strokeStyle = edge;
      fx.lineWidth = 0.8;
      fx.stroke();
    }

    function drawFlakes(ctx, layer) {
      const list = flakes[layer];
      const rainPath = [];
      for (const f of list) {
        if (f.u < P.rain) { rainPath.push(f); continue; }
        const r = f.r * P.size;
        if (layer === 2) {
          const s = r * (f.crystal ? 4.2 : 5);
          ctx.globalAlpha = f.alpha * (f.crystal ? 0.75 : 0.55);
          if (f.crystal) {
            ctx.setTransform(Math.cos(f.rot) * dpr, Math.sin(f.rot) * dpr, -Math.sin(f.rot) * dpr, Math.cos(f.rot) * dpr, f.x * dpr, f.y * dpr);
            ctx.drawImage(CRYSTAL, -s / 2, -s / 2, s, s);
            ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
          } else {
            ctx.drawImage(SOFT, f.x - s / 2, f.y - s / 2, s, s);
          }
        } else {
          const s = r * (layer === 0 ? 3 : 3.2);
          ctx.globalAlpha = f.alpha;
          ctx.drawImage(DOT, f.x - s / 2, f.y - s / 2, s, s);
        }
      }
      if (rainPath.length) {
        ctx.globalAlpha = layer === 0 ? 0.25 : layer === 1 ? 0.5 : 0.35;
        ctx.strokeStyle = 'rgba(190,220,255,1)';
        ctx.lineWidth = layer === 2 ? 1.6 : layer === 1 ? 1.1 : 0.8;
        ctx.lineCap = 'round';
        ctx.beginPath();
        for (const f of rainPath) {
          const len = 0.028 + layer * 0.01;
          ctx.moveTo(f.x - f.vx * len, f.y - f.vy * len);
          ctx.lineTo(f.x, f.y);
        }
        ctx.stroke();
      }
      ctx.globalAlpha = 1;
    }

    function drawBits() {
      for (const b of bits) {
        if (b.type === 'drop') {
          fx.globalAlpha = 0.85;
          fx.strokeStyle = 'rgba(175,215,255,1)';
          fx.lineWidth = b.r * 1.6;
          fx.lineCap = 'round';
          fx.beginPath();
          fx.moveTo(b.x, b.y - Math.min(9, 2 + b.vy * 0.02));
          fx.lineTo(b.x, b.y);
          fx.stroke();
        } else if (b.type === 'splash') {
          fx.globalAlpha = 0.7 * (1 - b.age / 0.45);
          fx.fillStyle = '#d5ebff';
          fx.fillRect(b.x - b.r / 2, b.y - b.r / 2, b.r, b.r);
        } else if (b.type === 'clump') {
          fx.globalAlpha = 1;
          fx.fillStyle = 'rgba(40,60,120,0.25)';
          fx.beginPath();
          fx.arc(b.x + 0.8, b.y + 1.2, b.r, 0, TAU);
          fx.fill();
          fx.fillStyle = '#f2f7ff';
          fx.beginPath();
          fx.arc(b.x, b.y, b.r, 0, TAU);
          fx.fill();
        } else {
          const s = b.r * 3.2;
          fx.globalAlpha = b.type === 'spin' ? 0.8 * (1 - b.age / 1.6) : 0.95;
          fx.drawImage(DOT, b.x - s / 2, b.y - s / 2, s, s);
        }
      }
      fx.globalAlpha = 1;
    }

    function drawBack(scrollY) {
      bx.setTransform(1, 0, 0, 1, 0, 0);
      bx.clearRect(0, 0, W, H);
      if (starTile) {
        const oy = -((scrollY * 0.04) % H);
        bx.globalAlpha = 1;
        bx.drawImage(starTile, 0, oy);
        bx.drawImage(starTile, 0, oy + H);
        bx.fillStyle = '#ffffff';
        for (const s of twinklers) {
          const a = 0.5 + 0.5 * Math.sin(t * s.f + s.p);
          let y = s.y + oy;
          if (y < 0) y += H;
          bx.globalAlpha = a * a * 0.9;
          bx.fillRect(s.x - s.r, y - 0.35, s.r * 2, 0.7);
          bx.fillRect(s.x - 0.35, y - s.r, 0.7, s.r * 2);
        }
      }
      drawFlakes(bx, 0);
    }

    // ---------- main loop
    let last = performance.now();
    function frame(now) {
      if (!running) return;
      const dt = Math.min(0.05, Math.max(0.001, (now - last) / 1000));
      last = now;
      t += dt;

      // Keep it light on slow machines.
      avg = avg * 0.95 + dt * 0.05;
      slow = avg > 0.026 ? slow + dt : Math.max(0, slow - dt);
      if (slow > 2.5 && quality > 0.35) {
        quality *= 0.75;
        slow = 0;
        if (quality < 0.7) resize();
      }

      if (Math.random() < dt * 0.12) gustTarget = rand(-1, 1) * (P.blow > 0 ? 34 : 18);
      gustTarget *= 1 - dt * 0.25;
      gust += (gustTarget - gust) * Math.min(1, dt * 0.8);
      wind = Math.sin(t * 0.11) * 12 + Math.sin(t * 0.37 + 1.3) * 6 + gust;

      const sy = window.scrollY;
      const scrolled = sy - lastScroll;
      lastScroll = sy;

      readLedges();
      for (const l of ledges) {
        if (!l.visible) continue;
        l.fade = Math.min(1, l.fade + dt * 1.4);
        stepLedge(l, dt);
        for (let k = l.ripples.length - 1; k >= 0; k--) {
          l.ripples[k].age += dt;
          if (l.ripples[k].age > 0.6) l.ripples.splice(k, 1);
        }
      }
      sweep();
      stepFlakes(dt, scrolled);
      stepBits(dt, scrolled);
      mouse.vx *= 1 - Math.min(1, dt * 6);
      mouse.vy *= 1 - Math.min(1, dt * 6);

      drawBack(sy);
      fx.setTransform(dpr, 0, 0, dpr, 0, 0);
      fx.clearRect(0, 0, W, H);
      const colours = snowColours();
      for (const l of ledges) if (l.visible) drawLedge(l, colours);
      fx.globalAlpha = 1;
      drawBits();
      drawFlakes(fx, 1);
      drawFlakes(fx, 2);

      requestAnimationFrame(frame);
    }
    requestAnimationFrame(frame);

    return {
      stop() {
        running = false;
        root.classList.remove('snowing');
      },
    };
  }
})();
