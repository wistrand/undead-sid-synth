// grains.html: the panel page's instrument without the panel, a melody, and a picture of
// what the grains do. The instrument is docs/undead_sid.wasm (crates/sid-web), once on the
// audio thread (grains-worklet.js) and once here, for the tables and the note's outline.
(() => {
  const VERSION = '2026.12.5.35';
  const ID = { CUTOFF: 10, LOW_PASS: 12, HIGH_PASS: 14, LEVEL: 1, CHIPS: 23, GRAINS: 40, LENGTH: 41, PLACE: 44, ONCE: 48, STACK: 49 };
  // Where the steps start from: a held sound and middling grains.
  const START = '40:1,41:300,42:24,43:60,44:15,45:0,46:30,47:8,48:0';
  // The opening of the Minuet in G from the notebook for Anna Magdalena Bach (Christian
  // Petzold, about 1725): [beat, beats, MIDI note], the tune and then the bass.
  const TEMPO = 126, BEATS = 24;
  const TUNE = [[0, 1, 74], [1, .5, 67], [1.5, .5, 69], [2, .5, 71], [2.5, .5, 72], [3, 1, 74], [4, 1, 67], [5, 1, 67],
    [6, 1, 76], [7, .5, 72], [7.5, .5, 74], [8, .5, 76], [8.5, .5, 78], [9, 1, 79], [10, 1, 67], [11, 1, 67],
    [12, 1, 72], [13, .5, 74], [13.5, .5, 72], [14, .5, 71], [14.5, .5, 69], [15, 1, 71], [16, .5, 72], [16.5, .5, 71], [17, .5, 69], [17.5, .5, 67],
    [18, 1, 66], [19, .5, 67], [19.5, .5, 69], [20, .5, 71], [20.5, .5, 67], [21, 3, 69]];
  const BASS = [[0, 2, 55], [2, 1, 57], [3, 3, 59], [6, 3, 60], [9, 3, 59], [12, 3, 57], [15, 3, 55], [18, 1, 62], [19, 1, 59], [20, 1, 55], [21, 1, 62], [22, 2, 50]];
  const SHAPE_RATE = 24000, SHAPE_SECONDS = 4, HELD_SECONDS = 3, COLUMNS = 400;

  const $ = (id) => document.getElementById(id);
  const status = $('status'), canvas = $('picture'), play = $('play'), hold = $('hold'), patchList = $('patch');
  let bytes = null, T = null, values = null, count = 0, patches = [], patch = -1;
  let audio = null, node = null, rate = 48000, captures = 0, sound = '', playing = false;
  let first = null, view = null, pos = 0, shape = null, shapeTimer = 0, drawn = false;
  const index = (id) => T.table_index(id);
  const range = (i) => [T.table_min(i), T.table_max(i)];
  const plainOf = (id) => { const i = index(id), [lo, hi] = range(i); return Math.round(lo + values[i] * (hi - lo)); };
  const setPlain = (id, plain) => { const i = index(id); if (i >= 0) values[i] = T.table_normalized(i, plain); };

  // What the note is captured from: every value but the grains' own, the filter's and the level.
  function soundNow() {
    const skip = new Set([ID.LEVEL, 10, 11, 12, 13, 14, 40, 41, 42, 43, 44, 45, 46, 47, 48].map(index));
    return Array.from(values).filter((v, i) => !skip.has(i)).join();
  }

  // The values go to the audio thread. A changed sound is captured there at once, as the
  // panel's RECAPTURE does: under the melody no key is let go for long enough.
  function send() {
    const now = soundNow();
    if (now !== sound) { sound = now; captures++; clearTimeout(shapeTimer); shapeTimer = setTimeout(outline, 120); }
    if (node) node.port.postMessage({ type: 'state', values: values.slice(), captures });
    show();
  }

  function choose(number) {
    patch = number;
    const table = new Float64Array(T.memory.buffer, T.table_patch(number), count);
    for (let i = 0; i < count; i++) if (!Number.isNaN(table[i])) values[i] = table[i];
    // Two chips, so that the tune and the bass both sound where a key is a whole chip (STACK).
    setPlain(ID.CHIPS, 2);
    patchList.value = String(number);
  }

  function set(list) {
    for (const pair of list.split(',')) {
      const [id, plain] = pair.split(':').map(Number);
      setPlain(id, plain);
    }
  }

  // The controls show the values.
  function show() {
    // A stroke: DENSITY is the grains a key starts.
    const stroke = plainOf(ID.ONCE) && !plainOf(45);
    for (const input of document.querySelectorAll('[data-id]')) {
      const id = Number(input.dataset.id), plain = plainOf(id);
      if (input.type === 'checkbox') input.checked = plain !== 0; else input.value = String(plain);
      const out = input.parentElement.querySelector('output');
      if (out && input.type !== 'checkbox') out.textContent = plain + (id === 42 ? (stroke ? ' a key' : ' a second') : input.dataset.unit ? ' ' + input.dataset.unit : '');
    }
    play.textContent = playing ? 'Stop' : 'Play the melody';
    play.setAttribute('aria-pressed', String(playing));
  }

  // One note of the sound on the chip alone, as the capture follows it: C4 held for three
  // seconds and let go for one. Its loudness, a column at a time. Half a second of work,
  // so in pieces, and given up when the sound changes on the way.
  let outlines = 0;
  async function outline() {
    const mine = ++outlines, x = T, v = values.slice(), total = SHAPE_RATE * SHAPE_SECONDS;
    v[index(ID.GRAINS)] = 0;
    v[index(ID.CHIPS)] = x.table_normalized(index(ID.CHIPS), 1);
    const put = (k1) => { new Float64Array(x.memory.buffer, x.synth_values(), count).set(v); x.synth_apply(0, k1, 0, 0); };
    const peaks = new Float32Array(COLUMNS);
    // The note before this one, let go.
    put(0);
    for (let done = 0; done < SHAPE_RATE / 4; done += 2000) x.synth_render(2000);
    put(1 << 28); // note 60
    for (let done = 0, let_go = false; done < total;) {
      if (!let_go && done >= SHAPE_RATE * HELD_SECONDS) { put(0); let_go = true; }
      const n = Math.min(2000, total - done);
      const left = new Float32Array(x.memory.buffer, x.synth_render(n), n);
      for (let i = 0; i < n; i++) { const c = Math.min(COLUMNS - 1, Math.floor((done + i) * COLUMNS / total)); const a = Math.abs(left[i]); if (a > peaks[c]) peaks[c] = a; }
      done += n;
      if (done % 12000 === 0) { await new Promise((next) => setTimeout(next)); if (mine !== outlines) return; }
    }
    shape = peaks;
    draw();
  }

  function melody() {
    const beat = 60 / TEMPO * rate, events = [];
    for (const [from, beats, note] of TUNE.concat(BASS)) {
      events.push({ at: Math.round(from * beat), note, on: true });
      events.push({ at: Math.round((from + beats * 0.9) * beat), note, on: false });
    }
    events.sort((a, b) => a.at - b.at || a.on - b.on);
    return { type: 'melody', events, length: Math.round(BEATS * beat) };
  }

  async function start() {
    if (audio) { if (audio.state !== 'running') await audio.resume(); return true; }
    try {
      audio = new AudioContext();
      await audio.audioWorklet.addModule('grains-worklet.js?v=' + VERSION);
      node = new AudioWorkletNode(audio, 'undead-grains', { numberOfInputs: 0, outputChannelCount: [2] });
      // A stack on the chip itself is three voices a key and louder than full scale.
      const limit = new DynamicsCompressorNode(audio, { threshold: -6, knee: 6, ratio: 20, attack: 0.002, release: 0.15 });
      node.connect(new GainNode(audio, { gain: 0.8 })).connect(limit).connect(audio.destination);
      await new Promise((ready, failed) => {
        node.port.onmessage = (e) => {
          const m = e.data;
          if (m.type === 'ready') { rate = m.rate; ready(); }
          else if (m.type === 'stopped') { status.textContent = 'The sound stopped: ' + m.text; failed(new Error(m.text)); }
          else if (m.type === 'view') { view = new DataView(m.grains.buffer); pos = m.pos; if (!drawn) { drawn = true; requestAnimationFrame(draw); } }
        };
        node.port.postMessage({ type: 'wasm', bytes: bytes.slice(0) });
      });
      node.port.postMessage(melody());
      node.port.postMessage({ type: 'state', values: values.slice(), captures });
      status.textContent = '';
      return true;
    } catch (err) {
      status.textContent = 'No sound here: ' + (err && err.message || err);
      audio = null;
      return false;
    }
  }

  async function setPlaying(on) {
    if (on && !(await start())) return;
    playing = on;
    if (node) node.port.postMessage({ type: 'play', on });
    show();
  }

  // ------------------------------------------------------------------ the picture
  function draw() {
    drawn = false;
    const css = getComputedStyle(document.documentElement), color = (name) => css.getPropertyValue(name).trim();
    const dpr = Math.min(devicePixelRatio || 1, 2), w = canvas.clientWidth, h = canvas.clientHeight;
    if (canvas.width !== Math.round(w * dpr)) { canvas.width = Math.round(w * dpr); canvas.height = Math.round(h * dpr); }
    const g = canvas.getContext('2d');
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, w, h);
    g.font = '11px ' + color('--mono');
    g.textBaseline = 'top';
    const pad = 8, top = 18, noteH = Math.round(h * 0.47), rollTop = top + noteH + 26, rollH = h - rollTop - 6, wide = w - 2 * pad;
    const mid = top + noteH / 2;
    // The captured note.
    g.fillStyle = color('--muted');
    g.fillText('ONE NOTE OF THE SOUND, C4, FOUR SECONDS', pad, 3);
    let source = false, end = 1, cursor = 0, grains = [];
    if (view && view.getBigUint64(0, true) >> 63n) {
      const word = view.getBigUint64(0, true);
      source = true;
      cursor = Number(word >> 16n & 0xFFFFn) / 65535;
      end = Number(word >> 32n & 0xFFFFn) / 65535;
      for (let i = 0, n = Number(word & 0xFFFFn); i < n && i < 24; i++) {
        const one = view.getBigUint64(8 * (i + 1), true);
        grains.push({ start: Number(one & 0xFFFFn) / 65535, length: Number(one >> 16n & 0xFFFFn) / 65535, played: Number(one >> 32n & 0xFFFFn) / 65535, serial: Number(one >> 48n & 0xFFFFn) });
      }
    }
    if (shape) {
      let most = 0.05;
      for (const p of shape) if (p > most) most = p;
      g.fillStyle = color('--border');
      g.beginPath();
      g.moveTo(pad, mid);
      for (let c = 0; c < COLUMNS; c++) g.lineTo(pad + c * wide / (COLUMNS - 1), mid - shape[c] / most * (noteH / 2 - 4));
      for (let c = COLUMNS - 1; c >= 0; c--) g.lineTo(pad + c * wide / (COLUMNS - 1), mid + shape[c] / most * (noteH / 2 - 4));
      g.fill();
    }
    const mark = (share, text, dash) => {
      const x = pad + share * wide;
      g.strokeStyle = color('--muted');
      g.setLineDash(dash);
      g.beginPath(); g.moveTo(x, top); g.lineTo(x, top + noteH); g.stroke();
      g.setLineDash([]);
      g.fillStyle = color('--muted');
      const width = g.measureText(text).width;
      g.fillText(text, Math.min(x + 4, w - pad - width), top + noteH + 4);
    };
    mark(HELD_SECONDS / SHAPE_SECONDS, 'KEY LET GO', [2, 3]);
    if (source && Math.abs(end - HELD_SECONDS / SHAPE_SECONDS) > 0.03) mark(end, 'SOUND ENDS', [5, 3]);
    if (source) {
      // Where grains are taken from now.
      g.fillStyle = color('--v1');
      g.fillRect(pad + cursor * wide - 1, top, 2, noteH);
      const rows = 12, row = (noteH - 8) / rows;
      for (const one of grains) {
        const y = top + 4 + (one.serial % rows) * row + row / 2, x = pad + one.start * wide, long = Math.max(2, one.length * wide);
        g.fillStyle = color('--accent');
        g.globalAlpha = 0.45;
        g.fillRect(x, y - 1, long, 2);
        g.globalAlpha = 1;
        g.fillStyle = color('--accent-2');
        g.fillRect(x, y - 2.5, Math.max(2, long * one.played), 5);
      }
      g.fillStyle = color('--text');
      const text = grains.length + (grains.length === 1 ? ' GRAIN' : ' GRAINS');
      g.fillText(text, w - pad - g.measureText(text).width, 3);
    } else if (view) {
      g.fillStyle = color('--text');
      const text = 'THE CHIP ITSELF';
      g.fillText(text, w - pad - g.measureText(text).width, 3);
    }
    // The melody.
    const beat = 60 / TEMPO * rate, at = playing ? pos / beat : -1;
    const low = 50, high = 79, step = rollH / (high - low + 1);
    g.fillStyle = color('--panel-2');
    g.fillRect(pad, rollTop, wide, rollH);
    for (const [notes, name] of [[BASS, '--v3'], [TUNE, '--v1']]) {
      for (const [from, beats, note] of notes) {
        const sounding = at >= from && at < from + beats * 0.9;
        g.fillStyle = color(name);
        g.globalAlpha = sounding ? 1 : 0.4;
        g.fillRect(pad + from / BEATS * wide, rollTop + (high - note) * step, Math.max(2, beats * 0.9 / BEATS * wide - 1), Math.max(2, step));
      }
    }
    g.globalAlpha = 1;
    if (at >= 0) { g.fillStyle = color('--text'); g.fillRect(pad + at / BEATS * wide, rollTop, 1, rollH); }
  }

  // ------------------------------------------------------------------ the page
  function wire() {
    for (const input of document.querySelectorAll('[data-id]')) {
      const id = Number(input.dataset.id), i = index(id);
      if (input.type === 'range') { [input.min, input.max] = range(i).map(String); if (input.dataset.max) input.max = input.dataset.max; }
      input.addEventListener('input', () => { setPlain(id, input.type === 'checkbox' ? Number(input.checked) : Number(input.value)); send(); });
    }
    for (let i = 0; i < patches.length; i++) patchList.append(new Option(patches[i], String(i)));
    patchList.addEventListener('change', () => { choose(Number(patchList.value)); send(); });
    play.addEventListener('click', () => setPlaying(!playing));
    // Back to what the page starts with: the first patch as it is written, every control with it.
    $('reset').addEventListener('click', () => {
      values.set(first);
      patch = Math.max(0, patches.indexOf('GRAIN STRINGS'));
      patchList.value = String(patch);
      for (const other of document.querySelectorAll('button.heard')) other.classList.remove('heard');
      send();
    });
    // One key for as long as the button is held: a single note to turn the controls under.
    const key = async (on) => { if (on && !(await start())) return; if (node) node.port.postMessage({ type: 'key', note: 60, on }); hold.classList.toggle('on', on); };
    hold.addEventListener('pointerdown', (e) => { hold.setPointerCapture(e.pointerId); key(true); });
    for (const name of ['pointerup', 'pointercancel']) hold.addEventListener(name, () => key(false));
    hold.addEventListener('keydown', (e) => { if ((e.key === ' ' || e.key === 'Enter') && !e.repeat) key(true); });
    hold.addEventListener('keyup', (e) => { if (e.key === ' ' || e.key === 'Enter') key(false); });
    for (const button of document.querySelectorAll('button[data-set], button[data-patch]')) {
      button.addEventListener('click', () => {
        const name = button.dataset.patch || 'GRAIN STRINGS', number = patches.indexOf(name);
        if (number >= 0) choose(number);
        if (button.dataset.set) set(button.dataset.set.replace('@', START));
        send();
        for (const other of document.querySelectorAll('button.heard')) other.classList.remove('heard');
        button.classList.add('heard');
        setPlaying(true);
      });
    }
    addEventListener('resize', draw);
    document.addEventListener('themechange', draw);
    document.addEventListener('visibilitychange', () => { if (document.hidden && playing) setPlaying(false); });
  }

  async function load() {
    try {
      const response = await fetch('undead_sid.wasm?v=' + VERSION);
      if (!response.ok) throw new Error('undead_sid.wasm: ' + response.status);
      bytes = await response.arrayBuffer();
      T = (await WebAssembly.instantiate(bytes, {})).instance.exports;
      if (!T.table_patch) throw new Error('an older undead_sid.wasm is cached: reload the page');
      T.synth_init(SHAPE_RATE);
      count = T.ui_value_count();
      values = new Float64Array(T.memory.buffer, T.synth_values(), count).slice();
      const text = new TextDecoder();
      for (let i = 0; i < T.table_patches(); i++) patches.push(text.decode(new Uint8Array(T.memory.buffer, T.table_name(i), T.table_name_length(i))));
      wire();
      choose(Math.max(0, patches.indexOf('GRAIN STRINGS')));
      first = values.slice();
      sound = soundNow();
      show();
      outline();
      play.disabled = hold.disabled = $('reset').disabled = false;
      status.textContent = '';
    } catch (err) {
      status.textContent = 'The instrument did not load: ' + (err && err.message || err);
    }
  }
  load();
})();
