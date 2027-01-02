// The lab's instrument editor: an instrument as a patch of a .sidpatch bank, version 1 of the
// format (undead-sid's docs/sidpatch.md), a JSON object on one line, as fields. Every change
// makes the patch again, the page's sid_lab.wasm turns it into the synth's values and program
// (edit_play), and the keyboard plays that. The patches are saved as a bank the plugin reads,
// in the export's track order; edits are kept in this browser by the tune's MD5.
// agent_docs/architecture-lab-editor.md.

// Bit, the lab's icon for it (docs/lab.html), its name.
const WAVES = [[0x10, 'triangle', 'Triangle'], [0x20, 'saw', 'Sawtooth'], [0x40, 'pulse', 'Pulse'], [0x80, 'noise', 'Noise']];
const MODES = ['lp', 'bp', 'hp'];
const MODE_ICONS = { lp: ['low-pass', 'Low-pass'], bp: ['band-pass', 'Band-pass'], hp: ['high-pass', 'High-pass'] };
const PULSES = [['-', 'the knob\'s width'], ['const', 'fixed'], ['sweep', 'sweep'], ['wrap', 'sweep that wraps'], ['pwm', 'between two widths']];
const PITCHES = [['steady', 'steady'], ['arp', 'arpeggio'], ['drum', 'fall'], ['vib', 'vibrato']];
// The chip's attack times in ms by register value; decay and release take three times as long.
const ATTACK_MS = [2, 8, 16, 24, 38, 56, 68, 80, 100, 250, 500, 800, 1000, 3000, 5000, 8000];
const SVG = 'http://www.w3.org/2000/svg';
const hex = (value, digits) => value.toString(16).toUpperCase().padStart(digits, '0');
const clamp = (value, low, high) => Math.max(low, Math.min(high, Math.round(Number(value) || 0)));

// ---- the patch ----

// The control register's bits and the filter's modes, as the format names them.
const BITS = [['gate', 0x01], ['sync', 0x02], ['ring', 0x04], ['test', 0x08], ['triangle', 0x10], ['saw', 0x20], ['pulse', 0x40], ['noise', 0x80]];
const MODE_NAMES = { lp: 'low', bp: 'band', hp: 'high' };

// A value as JSON on one line, as the analyzer and the export write it: ", " between items
// and ": " after a key.
function text(value) {
  if (Array.isArray(value)) return '[' + value.map(text).join(', ') + ']';
  if (value && typeof value === 'object') return '{' + Object.entries(value).filter(([, v]) => v !== undefined).map(([key, v]) => JSON.stringify(key) + ': ' + text(v)).join(', ') + '}';
  return JSON.stringify(value);
}

// A pitch table that is an arpeggio the fields can hold: whole semitones, each for as many
// calls as the others, up to eight, over and over. Null for any other.
function asArp(pitch) {
  const steps = pitch.steps, end = pitch.end || {};
  if (end.kind !== 'loop' || (end.from || 0) !== 0 || !steps.length || !steps.every((s) => Number.isInteger(s) && s % 100 === 0)) return null;
  for (let frames = Math.min(steps.length, 255); frames >= 1; frames--) {
    if (steps.length % frames || steps.length / frames > 8) continue;
    if (steps.every((s, i) => s === steps[i - i % frames])) return { kind: 'arp', notes: steps.filter((_, i) => i % frames === 0).map((s) => s / 100).join(','), frames };
  }
  return null;
}

// The fields of a patch. What they do not show is kept as it is: the envelope written again
// under the gate (steps), a table, a slide or a swell (a pitch of kind 'kept'), a cutoff that
// moves with the note (filter.moving), and in raw the id, the modulator, a clock and a rate.
export function parse(line) {
  let o;
  try { o = JSON.parse(line); } catch (err) { return null; }
  if (!o || typeof o !== 'object' || !o.envelope || !Array.isArray(o.wave) || !o.wave.length) return null;
  const word = (e) => (e.attack & 15) << 12 | (e.decay & 15) << 8 | (e.sustain & 15) << 4 | e.release & 15;
  const p = { raw: o, name: o.name, adsr: word(o.envelope), steps: (o.envelope.steps || []).map((step) => ({ ...step })), wave: [], loop: o.wave_loop ?? null, pulse: { kind: '-' }, pitch: { kind: 'steady' }, filter: null, cut: null };
  for (const step of o.wave) p.wave.push({ control: BITS.reduce((bits, [name, bit]) => bits | ((step.control || []).includes(name) ? bit : 0), 0), calls: step.frames ?? 1 });
  const q = o.pulse;
  if (q?.kind === 'fixed') p.pulse = { kind: 'const', width: q.width };
  else if (q?.kind === 'sweep' || q?.kind === 'wrap') p.pulse = { kind: q.kind, start: q.start, delta: q.step };
  else if (q?.kind === 'swing') p.pulse = { kind: 'pwm', low: q.low, high: q.high, delta: q.step, start: q.start };
  const t = o.pitch;
  if (t && t.kind !== 'steady') p.pitch = (t.kind === 'table' && asArp(t)) || { kind: 'kept', as: t };
  const f = o.filter;
  if (f) {
    const modes = MODES.filter((mode) => (f.modes || []).includes(MODE_NAMES[mode]));
    if (f.kind === 'routed') p.filter = { modes: [], cutoff: 1024, resonance: 0, routed: true };
    else if (f.kind === 'fixed') p.filter = { modes, cutoff: f.cutoff, resonance: f.resonance };
    else p.filter = { modes, cutoff: f.kind === 'table' ? f.steps[0] : f.start, resonance: f.resonance, moving: f };
  }
  if (o.cut) p.cut = { calls: o.cut.after, value: word(o.cut) };
  return p;
}

// What a pitch of kind 'kept' is, for the list of choices.
const keptName = (as) => as.kind === 'swell' ? 'a vibrato that grows' : as.kind === 'chords' ? 'a table for each chord' : as.end?.kind === 'slide' ? 'a slide' : 'a table';

const adsr = (value) => ({ attack: value >> 12 & 15, decay: value >> 8 & 15, sustain: value >> 4 & 15, release: value & 15 });

// The pitch the fields give, as the format has it.
function pitchOf(t) {
  if (t.kind === 'kept') return t.as;
  if (t.kind === 'arp') {
    const notes = String(t.notes).split(',').map((n) => clamp(n, -96, 96) * 100), frames = clamp(t.frames, 1, 255);
    return { kind: 'table', steps: notes.flatMap((note) => Array(frames).fill(note)), end: { kind: 'loop' } };
  }
  if (t.kind === 'drum') {
    // From so many semitones above the note down to it, and there it stays.
    const steps = [];
    for (;;) {
      const semitones = Math.max(0, t.total - t.per * steps.length);
      steps.push(clamp(semitones * 100, -32000, 32000));
      if (!(semitones > 0 && t.per > 0) || steps.length >= 1024) break;
    }
    return { kind: 'table', steps, end: { kind: 'hold' } };
  }
  if (t.kind === 'vib') {
    const period = clamp(t.period, 1, 255);
    return { kind: 'table', steps: Array.from({ length: period }, (_, call) => clamp(t.depth * 100 * Math.sin(call / period * 2 * Math.PI), -32000, 32000) + 0), end: { kind: 'loop' } };
  }
  return undefined;
}

// The cutoffs of a table or a sweep, all moved so that the first is 'cutoff'.
function filterOf(f) {
  if (!f) return undefined;
  if (f.routed && !f.modes.length) return { kind: 'routed' };
  const modes = f.modes.map((mode) => MODE_NAMES[mode]), m = f.moving;
  if (!m) return { kind: 'fixed', modes, resonance: f.resonance, cutoff: f.cutoff };
  if (m.kind === 'table') { const by = f.cutoff - m.steps[0]; return { kind: 'table', modes, resonance: f.resonance, steps: m.steps.map((step) => clamp(step + by, 0, 2047)), end: m.end }; }
  return { kind: m.kind, modes, resonance: f.resonance, start: f.cutoff, step: m.step };
}

export function compose(p) {
  const raw = p.raw || {}, q = p.pulse;
  const envelope = { kind: p.steps.length ? 'table' : 'fixed', ...adsr(p.adsr), steps: p.steps.length ? p.steps : undefined };
  const wave = p.wave.map(({ control, calls }) => ({ control: BITS.filter(([, bit]) => control & bit).map(([name]) => name), frames: calls > 1 ? calls : undefined }));
  const pulse = q.kind === 'const' ? { kind: 'fixed', width: q.width } : q.kind === 'sweep' || q.kind === 'wrap' ? { kind: q.kind, start: q.start, step: q.delta }
    : q.kind === 'pwm' ? { kind: 'swing', low: q.low, high: q.high, step: q.delta, start: q.start === undefined ? undefined : clamp(q.start, q.low, q.high) } : undefined;
  const cut = p.cut ? { kind: 'envelope', after: p.cut.calls, ...adsr(p.cut.value) } : undefined;
  return text({ id: raw.id ?? '1', name: p.name, clock: raw.clock, rate: raw.rate, envelope, wave, wave_loop: p.loop ?? undefined, pulse, pitch: pitchOf(p.pitch), filter: filterOf(p.filter), cut, modulator: raw.modulator });
}

// Whether two patches are the same instrument, however they are written.
export function same(a, b) {
  const [p, q] = [parse(a), parse(b)];
  return Boolean(p && q) && compose(p) === compose(q);
}

// The bank: every instrument's patch in the export's track order, edited or not. rate: cycles
// between two calls of the tune's player, 0 for a video frame. song: 0 for the first.
export function bank({ title, author, released, song, rate, model, lines }) {
  const clean = (value) => String(value || '').replace(/[\r\n]/g, ' ').trim();
  let notice = 'Derived from the tune: ' + (clean(title) || 'a tune without a title');
  if (clean(author)) notice += ', by: ' + clean(author);
  if (clean(released)) notice += ', released: ' + clean(released);
  notice += '. The rights to the tune stay with its original rights holders.';
  const head = { sidpatch: 1, rate: rate || undefined, model: model || undefined, notice, title: clean(title) || undefined, author: clean(author) || undefined, released: clean(released) || undefined, subsong: song + 1, tool: 'UndeadSID lab' };
  return '{\n' + Object.entries(head).filter(([, value]) => value !== undefined).map(([key, value]) => '  ' + JSON.stringify(key) + ': ' + JSON.stringify(value) + ',\n').join('')
    + '  "patches": [\n' + lines.map((line) => '    ' + line).join(',\n') + '\n  ]\n}\n';
}

// ---- kept in this browser ----

const DB = 'undead-sid.edits', STORE = 'edits';
function db() {
  return new Promise((resolve, reject) => {
    const asked = indexedDB.open(DB, 1);
    asked.onupgradeneeded = () => asked.result.createObjectStore(STORE);
    asked.onsuccess = () => resolve(asked.result);
    asked.onerror = () => reject(asked.error);
  });
}
// { index: { line, original } } for a tune's subsong, or {}.
export async function load(key) {
  try {
    const base = await db();
    return await new Promise((resolve) => {
      const asked = base.transaction(STORE).objectStore(STORE).get(key);
      asked.onsuccess = () => resolve(asked.result || {});
      asked.onerror = () => resolve({});
    });
  } catch (err) { return {}; }
}
export async function save(key, edits) {
  try {
    const base = await db();
    const store = base.transaction(STORE, 'readwrite').objectStore(STORE);
    if (Object.keys(edits).length) store.put(edits, key); else store.delete(key);
  } catch (err) { /* not kept, then */ }
}

// ---- the envelope, drawn ----

// The envelope as a shape with three handles: the attack's peak (drag sideways), the decay's
// end (sideways for the decay, up and down for the sustain) and the release's end. Times are
// drawn on a scale that grows slower than they do, so 2 ms and 24 s both fit.
function envelope(p, changed, moved) {
  const W = 420, H = 120, TOP = 12, BOTTOM = 92, SEG = 120, HOLD = 50;
  const span = (ms) => Math.log(1 + ms / 2) / Math.log(1 + 24000 / 2) * SEG;
  const svg = document.createElementNS(SVG, 'svg');
  svg.setAttribute('viewBox', '0 0 ' + W + ' ' + H);
  svg.setAttribute('class', 'envelope');
  svg.setAttribute('role', 'img');
  const el = (tag, attrs) => { const node = document.createElementNS(SVG, tag); for (const [k, v] of Object.entries(attrs)) node.setAttribute(k, v); svg.append(node); return node; };
  const field = (shift) => p.adsr >> shift & 15;
  const set = (shift, value) => { const now = p.adsr & ~(15 << shift) | value << shift; if (now !== p.adsr) { p.adsr = now; changed(); draw(); moved(); } };
  for (const level of [0, 0.5, 1]) el('line', { x1: 8, x2: W - 8, y1: BOTTOM - level * (BOTTOM - TOP), y2: BOTTOM - level * (BOTTOM - TOP), class: 'grid' });
  const path = el('path', { class: 'shape' });
  const labels = el('text', { x: 8, y: H - 4, class: 'label' });
  const handles = [12, 8, 0].map((shift) => el('circle', { r: 7, class: 'handle', tabindex: 0, 'data-shift': shift }));
  const y = (level) => BOTTOM - level * (BOTTOM - TOP);
  let points = null;
  function draw() {
    const a = ATTACK_MS[field(12)], d = ATTACK_MS[field(8)] * 3, s = field(4) / 15, r = ATTACK_MS[field(0)] * 3;
    const x0 = 10, xa = x0 + span(a), xd = xa + span(d), xs = xd + HOLD, xr = xs + span(r);
    points = { x0, xa, xd, xs, xr };
    // Decay and release fall as the chip's do: quickly at first.
    const curve = (from, to, high, low) => 'C ' + (from + (to - from) * 0.25) + ' ' + y(low + (high - low) * 0.25) + ' ' + (from + (to - from) * 0.5) + ' ' + y(low) + ' ' + to + ' ' + y(low);
    path.setAttribute('d', 'M ' + x0 + ' ' + y(0) + ' L ' + xa + ' ' + y(1) + ' ' + curve(xa, xd, 1, s) + ' L ' + xs + ' ' + y(s) + ' ' + curve(xs, xr, s, 0));
    const at = [[xa, y(1)], [xd, y(s)], [xr, y(0)]];
    handles.forEach((h, i) => { h.setAttribute('cx', at[i][0]); h.setAttribute('cy', at[i][1]); });
    const time = (ms) => ms >= 1000 ? (ms / 1000).toFixed(ms >= 10000 ? 0 : 1) + ' s' : ms + ' ms';
    labels.textContent = 'A ' + time(a) + '   D ' + time(d) + '   S ' + field(4) + '/15   R ' + time(r) + '   (' + hex(p.adsr, 4) + ')';
    handles[0].setAttribute('aria-label', 'Attack ' + time(a));
    handles[1].setAttribute('aria-label', 'Decay ' + time(d) + ', sustain ' + field(4));
    handles[2].setAttribute('aria-label', 'Release ' + time(r));
  }
  // The register value whose time is drawn nearest to a width.
  const nearest = (width, times) => times.reduce((best, ms, i) => Math.abs(span(ms) - width) < Math.abs(span(times[best]) - width) ? i : best, 0);
  const toSvg = (event) => { const box = svg.getBoundingClientRect(); return [(event.clientX - box.left) * W / box.width, (event.clientY - box.top) * H / box.height]; };
  handles.forEach((handle, i) => {
    handle.addEventListener('pointerdown', (event) => { event.preventDefault(); handle.setPointerCapture(event.pointerId); handle.classList.add('held'); });
    handle.addEventListener('pointerup', () => handle.classList.remove('held'));
    handle.addEventListener('pointermove', (event) => {
      if (!handle.hasPointerCapture(event.pointerId)) return;
      const [px, py] = toSvg(event);
      if (i === 0) set(12, nearest(px - points.x0, ATTACK_MS));
      if (i === 1) {
        set(8, nearest(px - points.xa, ATTACK_MS.map((ms) => ms * 3)));
        set(4, Math.max(0, Math.min(15, Math.round((BOTTOM - py) / (BOTTOM - TOP) * 15))));
      }
      if (i === 2) set(0, nearest(px - points.xs, ATTACK_MS.map((ms) => ms * 3)));
    });
    // Arrow keys: sideways the time, up and down the sustain.
    handle.addEventListener('keydown', (event) => {
      const shift = [12, 8, 0][i], by = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
      if (by) set(shift, Math.max(0, Math.min(15, field(shift) + by)));
      else if (i === 1 && (event.key === 'ArrowUp' || event.key === 'ArrowDown')) set(4, Math.max(0, Math.min(15, field(4) + (event.key === 'ArrowUp' ? 1 : -1))));
      else return;
      event.preventDefault();
    });
  });
  draw();
  return svg;
}


// ---- drawn programs ----

// A drawing with handles to drag: render(api) draws it anew after every change, and puts its
// handles with api.handle(x, y, drag); a drag calls drag(x, y) in the drawing's units and
// redraws when that changed anything. done(): after a drag, for the numbers beside it.
function plot(W, H, render, changed, done) {
  const svg = document.createElementNS(SVG, 'svg');
  svg.setAttribute('viewBox', '0 0 ' + W + ' ' + H);
  svg.setAttribute('class', 'plot');
  let handles = [], active = -1;
  const api = {
    W, H,
    el(tag, attrs, text) {
      const node = document.createElementNS(SVG, tag);
      for (const [k, v] of Object.entries(attrs)) node.setAttribute(k, v);
      if (text !== undefined) node.textContent = text;
      svg.append(node);
      return node;
    },
    // start(x, y), if given, is told where a drag of it begins.
    handle(x, y, drag, title, start) {
      handles.push({ x, y, drag, start });
      const node = api.el('circle', { cx: x, cy: y, r: 6, class: 'handle' + (handles.length - 1 === active ? ' held' : '') });
      if (title) node.append(Object.assign(document.createElementNS(SVG, 'title'), { textContent: title }));
    },
  };
  function draw() { svg.replaceChildren(); handles = []; render(api); }
  const at = (event) => { const box = svg.getBoundingClientRect(); return [(event.clientX - box.left) * W / box.width, (event.clientY - box.top) * H / box.height]; };
  svg.addEventListener('pointerdown', (event) => {
    const [x, y] = at(event);
    let best = -1, distance = 16;
    handles.forEach((h, i) => { const d = Math.hypot(h.x - x, h.y - y); if (d < distance) { distance = d; best = i; } });
    if (best < 0) return;
    event.preventDefault();
    active = best;
    handles[best].start?.(x, y);
    svg.setPointerCapture(event.pointerId);
    draw();
  });
  svg.addEventListener('pointermove', (event) => {
    if (active < 0 || !svg.hasPointerCapture(event.pointerId)) return;
    if (handles[active].drag(...at(event))) { changed(); draw(); }
  });
  const up = () => { if (active < 0) return; active = -1; done(); };
  svg.addEventListener('pointerup', up);
  svg.addEventListener('pointercancel', up);
  draw();
  return svg;
}

// Calls shown along a program's drawing, and the margins.
const CALLS = 48, LEFT = 34, RIGHT = 8, PW = 420, PH = 100, PT = 8, PB = 84;
const callX = (call) => LEFT + call / CALLS * (PW - LEFT - RIGHT);
const xCall = (x) => (x - LEFT) / (PW - LEFT - RIGHT) * CALLS;
function axes(api, top, bottom, label) {
  for (const [value, y] of [[top, PT], [bottom, PB]]) api.el('text', { x: LEFT - 4, y: y + 4, class: 'label', 'text-anchor': 'end' }, String(value));
  api.el('line', { x1: LEFT, x2: PW - RIGHT, y1: PB, y2: PB, class: 'grid' });
  api.el('line', { x1: LEFT, x2: PW - RIGHT, y1: PT, y2: PT, class: 'grid' });
  api.el('text', { x: PW - RIGHT, y: PH - 2, class: 'label', 'text-anchor': 'end' }, label);
}
const line = (api, points, cls = 'shape') => api.el('polyline', { points: points.map(([x, y]) => x.toFixed(1) + ',' + y.toFixed(1)).join(' '), class: cls });

// The pulse width over the first calls, as sid-instrument plays it.
function pulseWidths(q) {
  const out = [];
  for (let call = 0; call <= CALLS; call++) {
    if (q.kind === 'const') out.push(q.width);
    else if (q.kind === 'sweep') out.push(Math.max(0, Math.min(4095, q.start + q.delta * call)));
    else if (q.kind === 'wrap') out.push(((q.start + q.delta * call) % 4096 + 4096) % 4096);
    else if (q.kind === 'pwm') {
      if (q.high <= q.low || !q.delta) { out.push(q.low); continue; }
      let w = Math.max(q.low, Math.min(q.high, q.start ?? q.low)), up = true;
      for (let i = 0; i < call; i++) { if (up) { w = Math.min(q.high, w + q.delta); if (w === q.high) up = false; } else { w = Math.max(q.low, w - q.delta); if (w === q.low) up = true; } }
      out.push(w);
    } else out.push(null);
  }
  return out;
}
function pulsePlot(q, changed, done) {
  const y = (w) => PB - w / 4095 * (PB - PT), yw = (py) => clamp((PB - py) / (PB - PT) * 4095, 0, 4095);
  return plot(PW, PH, (api) => {
    axes(api, 4095, 0, 'width over ' + CALLS + ' calls');
    if (q.kind === '-') { api.el('text', { x: PW / 2, y: PH / 2, class: 'label', 'text-anchor': 'middle' }, 'the knob\'s width, steady'); return; }
    const widths = pulseWidths(q);
    // A wrap jumps from one end to the other: drawn as separate pieces.
    let piece = [];
    widths.forEach((w, call) => {
      if (piece.length && Math.abs(w - widths[call - 1]) > 2048) { line(api, piece); piece = []; }
      piece.push([callX(call), y(w)]);
    });
    line(api, piece);
    if (q.kind === 'const') api.handle(callX(CALLS / 2), y(q.width), (_, py) => { const v = yw(py); if (v === q.width) return false; q.width = v; return true; }, 'Width');
    if (q.kind === 'sweep' || q.kind === 'wrap') {
      api.handle(callX(0), y(q.start), (_, py) => { const v = yw(py); if (v === q.start) return false; q.start = v; return true; }, 'Start');
      // The width 16 calls on: how much it changes a call.
      const at = 16, end = q.kind === 'sweep' ? Math.max(0, Math.min(4095, q.start + q.delta * at)) : widths[at];
      api.handle(callX(at), y(end), (_, py) => { const v = Math.round((yw(py) - q.start) / at); if (v === q.delta) return false; q.delta = v; return true; }, 'Change a call');
    }
    if (q.kind === 'pwm') {
      api.handle(callX(0), y(q.low), (_, py) => { const v = Math.min(yw(py), q.high); if (v === q.low) return false; q.low = v; return true; }, 'Lowest width');
      // The first peak: up and down the highest width, sideways how soon it gets there.
      const calls = Math.max(1, Math.ceil((q.high - q.low) / Math.max(1, q.delta)));
      api.handle(callX(Math.min(calls, CALLS)), y(q.high), (px, py) => {
        const high = Math.max(yw(py), q.low), reach = Math.max(1, Math.round(xCall(px)));
        const delta = Math.max(1, Math.round((high - q.low) / reach));
        if (high === q.high && delta === q.delta) return false;
        q.high = high; q.delta = delta; return true;
      }, 'Highest width, and how soon');
    }
  }, changed, done);
}

// The pitch over the first calls, in semitones from the note; null where it is a fixed
// frequency (a table's =HHHH step).
function pitchCurve(t) {
  const out = [];
  if (t.kind === 'arp') {
    const notes = t.notes.split(',').map(Number);
    for (let call = 0; call <= CALLS; call++) out.push(notes[Math.floor(call / Math.max(1, t.frames)) % notes.length]);
  } else if (t.kind === 'drum') {
    for (let call = 0; call <= CALLS; call++) out.push(Math.max(0, Math.min(Math.max(0, t.total), t.total - Math.max(0, t.per) * call)));
  } else if (t.kind === 'vib') {
    for (let call = 0; call <= CALLS; call++) { const phase = (call / Math.max(1, t.period)) % 1; out.push(t.depth * (phase < 0.25 ? phase * 4 : phase < 0.75 ? 2 - phase * 4 : phase * 4 - 4)); }
  } else if (t.kind === 'kept' && t.as.kind === 'table' && t.as.end?.kind !== 'slide') {
    // A step in register units is drawn as the interval it is at middle C (register 4455).
    const list = t.as.steps.map((s) => typeof s === 'number' ? s / 100 : 'offset' in s ? 12 * Math.log2(Math.max(1, 4455 + s.offset) / 4455) : null);
    const back = t.as.end?.kind === 'loop' ? t.as.end.from || 0 : -1;
    for (let call = 0; call <= CALLS; call++) {
      let i = call;
      if (i >= list.length) i = back >= 0 ? back + (call - list.length) % Math.max(1, list.length - back) : list.length - 1;
      out.push(list[i]);
    }
  } else for (let call = 0; call <= CALLS; call++) out.push(0);
  return out;
}
function pitchPlot(t, changed, done) {
  return plot(PW, PH, (api) => {
    const values = pitchCurve(t).filter((v) => v !== null);
    const range = Math.max(2, Math.ceil(Math.max(...values.map(Math.abs), 1)));
    const mid = (PT + PB) / 2, y = (st) => mid - st / range * (PB - PT) / 2, yst = (py) => (mid - py) / ((PB - PT) / 2) * range;
    axes(api, '+' + range, -range, 'semitones over ' + CALLS + ' calls');
    api.el('line', { x1: LEFT, x2: PW - RIGHT, y1: mid, y2: mid, class: 'grid' });
    if (t.kind === 'kept' && !(t.as.kind === 'table' && t.as.end?.kind !== 'slide')) { api.el('text', { x: PW / 2, y: PT + 14, class: 'label', 'text-anchor': 'middle' }, keptName(t.as) + ', as the tune has it'); return; }
    const curve = pitchCurve(t);
    const steps = [];
    curve.forEach((v, call) => { if (v !== null) steps.push([callX(call), y(v)], [callX(call + 1), y(v)]); });
    line(api, steps.filter(([x]) => x <= PW - RIGHT));
    if (t.kind === 'arp') {
      const notes = t.notes.split(',').map(Number);
      notes.forEach((n, i) => api.handle(callX(Math.min(CALLS, i * t.frames + t.frames / 2)), y(n), (_, py) => {
        const v = clamp(yst(py), -96, 96); if (v === notes[i]) return false;
        notes[i] = v; t.notes = notes.join(','); return true;
      }, 'Step ' + (i + 1)));
    }
    if (t.kind === 'drum') {
      api.handle(callX(0), y(t.total), (_, py) => { const v = clamp(yst(py), -96, 96); if (v === t.total) return false; t.total = v; return true; }, 'Where it starts');
      const at = Math.min(CALLS, Math.max(1, Math.round(t.per > 0 ? t.total / t.per / 2 : 8)));
      api.handle(callX(at), y(Math.max(0, t.total - t.per * at)), (_, py) => {
        const v = Math.max(0, Math.round((t.total - yst(py)) / at * 10) / 10); if (v === t.per) return false; t.per = v; return true;
      }, 'How fast it falls');
    }
    if (t.kind === 'vib') {
      api.handle(callX(t.period / 4), y(t.depth), (px, py) => {
        const depth = Math.max(0, Math.round(yst(py) * 20) / 20), period = clamp(xCall(px) * 4, 1, 255);
        if (depth === t.depth && period === t.period) return false;
        t.depth = depth; t.period = period; return true;
      }, 'Depth, and how fast');
    }
  }, changed, done);
}

// The filter: cutoff along, resonance up; the shape is the mode's, drawn, not measured.
// With chip (lab.js's filterChip): the chip's own response, as the Filter card draws it, its
// frequency along on a log scale from 20 Hz to 20 kHz and its gain up from -48 to +24 dB; the
// handle is the cutoff's frequency along and the resonance up. Without: a sketch.
const MODE_BITS = { lp: 0x10, bp: 0x20, hp: 0x40 };
function filterPlot(f, changed, done, chip) {
  if (chip && chip.hz(0) > 0) return plot(PW, PH, (api) => {
    const LOW = 20, HIGH = 20000, TOP = 24, BOTTOM = -48, room = PW - LEFT - RIGHT;
    const x = (hz) => LEFT + Math.log(hz / LOW) / Math.log(HIGH / LOW) * room, y = (db) => PT + (TOP - Math.max(BOTTOM, Math.min(TOP, db))) / (TOP - BOTTOM) * (PB - PT);
    axes(api, '+24', '-48', 'Hz along, dB and resonance up');
    for (const [hz, name] of [[100, '100'], [1000, '1k'], [10000, '10k']]) {
      api.el('line', { x1: x(hz), x2: x(hz), y1: PT, y2: PB, class: 'grid' });
      api.el('text', { x: x(hz) + 2, y: PT + 9, class: 'label' }, name);
    }
    api.el('line', { x1: LEFT, x2: PW - RIGHT, y1: y(0), y2: y(0), class: 'grid' });
    const mode = f.modes.reduce((bits, m) => bits | (MODE_BITS[m] || 0), 0);
    const count = Math.round(room / 2) + 1;
    const gains = mode ? chip.curve(f.cutoff, f.resonance, mode, count) : null;
    if (gains) line(api, gains.map((gain, i) => [LEFT + i / (count - 1) * room, y(gain)]));
    const hz = chip.hz(f.cutoff);
    api.el('line', { x1: x(hz), x2: x(hz), y1: PT, y2: PB, class: 'grid' });
    // The cutoff drawn under the pointer (lab.js's cutoffAt: of the many the 6581 draws within
    // a pixel, the one nearest the last).
    api.handle(x(hz), PB - f.resonance / 15 * (PB - PT), (px, py) => {
      const cutoff = chip.pick(Math.max(0, Math.min(1, (px - LEFT) / room)), f.cutoff, 1.5 / room);
      const resonance = clamp((PB - py) / (PB - PT) * 15, 0, 15);
      if (cutoff === f.cutoff && resonance === f.resonance) return false;
      f.cutoff = cutoff; f.resonance = resonance; return true;
    }, 'Cutoff ' + f.cutoff + ' of 2047, ' + (hz < 1000 ? hz.toFixed(0) + ' Hz' : (hz / 1000).toFixed(1) + ' kHz') + ': drag along for the cutoff, up and down for the resonance');
  }, changed, done);
  return plot(PW, PH, (api) => {
    const x = (c) => LEFT + c / 2047 * (PW - LEFT - RIGHT), y = (g) => PB - g * (PB - PT);
    axes(api, 15, 0, 'cutoff 0 to 2047 along, resonance up');
    const fc = x(f.cutoff), peak = f.resonance / 15 * 0.35;
    const points = [];
    for (let px = LEFT; px <= PW - RIGHT; px += 3) {
      const d = (px - fc) / 40;
      const lp = d < 0 ? 0.6 : 0.6 * Math.exp(-d), hp = d > 0 ? 0.6 : 0.6 * Math.exp(d), bp = 0.6 * Math.exp(-Math.abs(d));
      let g = 0;
      if (f.modes.includes('lp')) g = Math.max(g, lp);
      if (f.modes.includes('bp')) g = Math.max(g, bp);
      if (f.modes.includes('hp')) g = Math.max(g, hp);
      g += peak * Math.exp(-d * d * 2);
      points.push([px, y(Math.min(1, g))]);
    }
    line(api, points);
    api.handle(fc, y(f.resonance / 15), (px, py) => {
      const cutoff = clamp((px - LEFT) / (PW - LEFT - RIGHT) * 2047, 0, 2047), resonance = clamp((PB - py) / (PB - PT) * 15, 0, 15);
      if (cutoff === f.cutoff && resonance === f.resonance) return false;
      f.cutoff = cutoff; f.resonance = resonance; return true;
    }, 'Cutoff along, resonance up');
  }, changed, done);
}

// The waveform steps along the calls: each a block in the colors of its waveforms; the right
// edge of a block drags its length.
// In the instrument's own color, as the list shows it (not the voices': an instrument plays on
// any of them), each waveform named by the lab's icon.
function wavePlot(p, changed, done, color = 'var(--accent-2)') {
  // Fewer calls than the other drawings: most steps last one or two.
  const H = 44, SHOWN = 24, scale = (PW - LEFT - RIGHT) / SHOWN;
  return plot(PW, H, (api) => {
    let call = 0;
    p.wave.forEach((step, i) => {
      if (call >= SHOWN) return;
      const last = i === p.wave.length - 1;
      const length = last && p.loop === null ? Math.max(1, SHOWN - call) : step.calls;
      const x0 = LEFT + call * scale, x1 = Math.min(PW - RIGHT, LEFT + (call + length) * scale);
      const waves = WAVES.filter(([bit]) => step.control & bit);
      const band = (H - 14) / Math.max(1, waves.length);
      waves.forEach(([, name], k) => {
        const top = 4 + k * band, width = Math.max(1, x1 - x0 - 1);
        api.el('rect', { x: x0, y: top, width, height: Math.max(1, band - 1), fill: color, opacity: step.control & 1 ? 0.9 : 0.4 });
        const size = Math.min(14, band - 2);
        if (width >= size + 4 && size >= 7) api.el('use', { href: '#i-' + name, x: x0 + 2, y: top + (band - 1 - size) / 2, width: size, height: size, class: 'waveIcon' });
      });
      if (!waves.length) api.el('rect', { x: x0, y: 4, width: Math.max(1, x1 - x0 - 1), height: H - 14, class: 'silent' });
      api.el('text', { x: x0 + 3, y: H - 1, class: 'label' }, String(i + 1));
      if (!(last && p.loop === null)) api.handle(x1, (H - 10) / 2 + 2, (px) => {
        const v = clamp((px - x0) / scale, 1, 255); if (v === step.calls) return false; step.calls = v; return true;
      }, 'Length of step ' + (i + 1));
      call += length;
    });
    api.el('text', { x: LEFT - 4, y: H / 2, class: 'label', 'text-anchor': 'end' }, 'steps');
  }, changed, done);
}

// ---- the fields ----

// p: the parsed line, changed in place; changed(): after every change. original: the tune's.
// icon(name, title): the lab's icons, so the waveforms and filter modes look as elsewhere on the page.
export function form(make, p, changed, original, icon, chip = null, color) {
  const box = make('div', { className: 'patchEdit' });
  const row = (label, ...nodes) => make('div', { className: 'editRow' }, make('span', { className: 'editLabel', textContent: label }), ...nodes);
  const number = (value, min, max, title, set, step = 1) => {
    const input = make('input', { type: 'number', min, max, step, value, title, className: 'num' });
    input.style.width = (String(Math.max(Math.abs(min), max)).length + (min < 0 ? 1 : 0) + (step < 1 ? 2 : 0) + 4) + 'ch';
    input.setAttribute('aria-label', title);
    input.addEventListener('change', () => { set(Number(input.value)); changed(); draw(); });
    return input;
  };
  const hexInput = (value, digits, title, set) => {
    const input = make('input', { type: 'text', value: hex(value, digits), title, className: 'text', maxLength: digits, spellcheck: false });
    input.style.width = (digits + 3) + 'ch';
    input.setAttribute('aria-label', title);
    input.addEventListener('change', () => {
      const v = parseInt(input.value, 16);
      if (Number.isFinite(v)) set(Math.max(0, Math.min(16 ** digits - 1, v)));
      changed(); draw();
    });
    return input;
  };
  const choice = (value, options, title, set) => {
    const select = make('select', { title });
    select.setAttribute('aria-label', title);
    for (const [key, text] of options) select.append(make('option', { value: key, textContent: text }));
    select.value = value;
    select.addEventListener('change', () => { set(select.value); changed(); draw(); });
    return select;
  };
  function draw() {
    box.replaceChildren();
    // Envelope.
    const env = [['Attack', 12], ['Decay', 8], ['Sustain', 4], ['Release', 0]].map(([title, shift]) => make('label', { className: 'muted fine' }, title[0] + ' ', number(p.adsr >> shift & 15, 0, 15, title + ', 0 to 15', (v) => { p.adsr = p.adsr & ~(15 << shift) | clamp(v, 0, 15) << shift; })));
    // The numbers follow the handles, and the handles the numbers (draw() makes both anew).
    const inputs = env.map((label) => label.querySelector('input'));
    box.append(row('Envelope', envelope(p, changed, () => [12, 8, 4, 0].forEach((shift, i) => { inputs[i].value = p.adsr >> shift & 15; }))), row('', ...env));
    if (p.steps.length) {
      // What the tune writes under the gate is kept as it is, or dropped.
      const drop = make('button', { type: 'button', textContent: 'Drop', title: 'Play the envelope above for the whole note' });
      drop.addEventListener('click', () => { p.steps = []; changed(); draw(); });
      const told = p.steps.map((step) => 'at call ' + step.at + ' ' + hex(step.attack << 12 | step.decay << 8 | step.sustain << 4 | step.release, 4)).join(', ');
      box.append(row('', make('span', { className: 'muted fine', textContent: 'Written again while the note is held, as the tune does: ' + told }), drop));
    }
    // Waveform steps.
    const steps = make('div', { className: 'steps' });
    p.wave.forEach((step, i) => {
      const last = i === p.wave.length - 1;
      const bits = WAVES.map(([bit, symbol, title]) => {
        const on = make('button', { type: 'button', className: 'bit only', title }, icon(symbol));
        on.setAttribute('aria-label', title);
        on.setAttribute('aria-pressed', String(Boolean(step.control & bit)));
        on.addEventListener('click', () => { step.control ^= bit; changed(); draw(); });
        return on;
      });
      const gate = make('button', { type: 'button', className: 'bit', textContent: 'Gate', title: 'The gate: off in a step clears it while the note is held, as a drum played for one call' });
      gate.setAttribute('aria-pressed', String(Boolean(step.control & 1)));
      gate.addEventListener('click', () => { step.control ^= 1; changed(); draw(); });
      const parts = [make('span', { className: 'stepNo', textContent: String(i + 1) }), ...bits, gate];
      // Ring and sync are never offered: they depend on the other voices.
      if (step.control & 0x06) {
        const clear = make('button', { type: 'button', className: 'warn', title: 'Ring modulation or hard sync by the voice before it: how it sounds depends on what that voice plays, which an instrument does not have. Click to clear it.' });
        clear.textContent = [step.control & 4 && 'ring', step.control & 2 && 'sync'].filter(Boolean).join(', ') + ' ×';
        clear.addEventListener('click', () => { step.control &= ~0x06; changed(); draw(); });
        parts.push(clear);
      }
      if (step.control & 0x08) parts.push(make('span', { className: 'warn', textContent: 'test', title: 'The test bit: an instrument plays it as written' }));
      parts.push(last && p.loop === null ? make('span', { className: 'muted fine', textContent: 'held' }) : number(step.calls, 1, 255, 'Calls this step lasts', (v) => { step.calls = clamp(v, 1, 255); }));
      if (p.wave.length > 1) {
        const remove = make('button', { type: 'button', className: 'only', title: 'Remove this step' }, '×');
        remove.setAttribute('aria-label', 'Remove step ' + (i + 1));
        remove.addEventListener('click', () => { p.wave.splice(i, 1); if (p.loop !== null && p.loop >= p.wave.length) p.loop = null; changed(); draw(); });
        parts.push(remove);
      }
      steps.append(make('div', { className: 'step' }, ...parts));
    });
    const add = make('button', { type: 'button', textContent: 'Add a step', title: 'Up to eight steps play in the plugin' });
    add.disabled = p.wave.length >= 8;
    add.addEventListener('click', () => { const last = p.wave[p.wave.length - 1]; p.wave.push({ control: last.control, calls: 1 }); changed(); draw(); });
    const loop = choice(p.loop === null ? '' : String(p.loop), [['', 'last step held'], ...p.wave.map((_, i) => [String(i), 'then back to step ' + (i + 1)])], 'After the last step', (v) => { p.loop = v === '' ? null : Number(v); });
    box.append(row('Waveform', wavePlot(p, changed, draw, color)), row('', steps), row('', add, loop));
    // Pulse.
    const q = p.pulse, pulse = [choice(q.kind, PULSES, 'Pulse width', (v) => {
      const width = q.width ?? q.start ?? q.low ?? 2048;
      p.pulse = v === 'const' ? { kind: v, width } : v === 'sweep' || v === 'wrap' ? { kind: v, start: width, delta: q.delta ?? 16 } : v === 'pwm' ? { kind: v, low: q.low ?? 512, high: q.high ?? 3584, delta: Math.abs(q.delta ?? 32) } : { kind: '-' };
    })];
    if (q.kind === 'const') pulse.push(number(q.width, 0, 4095, 'Width, 0 to 4095', (v) => { q.width = clamp(v, 0, 4095); }));
    if (q.kind === 'sweep' || q.kind === 'wrap') pulse.push(number(q.start, 0, 4095, 'Start width', (v) => { q.start = clamp(v, 0, 4095); }), number(q.delta, -4095, 4095, 'Change per call', (v) => { q.delta = clamp(v, -4095, 4095); }));
    if (q.kind === 'pwm') pulse.push(number(q.low, 0, 4095, 'Lowest width', (v) => { q.low = clamp(v, 0, 4095); }), number(q.high, 0, 4095, 'Highest width', (v) => { q.high = clamp(v, 0, 4095); }), number(q.delta, 1, 4095, 'Change per call', (v) => { q.delta = clamp(v, 1, 4095); }));
    box.append(row('Pulse', pulsePlot(q, changed, draw)), row('', ...pulse));
    // Pitch.
    const t = p.pitch, options = t.kind === 'kept' ? [['kept', 'as the tune has it: ' + keptName(t.as)], ...PITCHES] : PITCHES;
    const pitch = [choice(t.kind, options, 'Pitch', (v) => {
      p.pitch = v === 'arp' ? { kind: v, notes: '0,4,7', frames: 1 } : v === 'drum' ? { kind: v, total: 24, per: 2 } : v === 'vib' ? { kind: v, depth: 0.25, period: 8 } : v === 'kept' ? t : { kind: 'steady' };
    })];
    if (t.kind === 'arp') {
      const notes = make('input', { type: 'text', value: t.notes, title: 'Semitones from the note, by commas, up to eight', className: 'text' });
      notes.setAttribute('aria-label', 'Arpeggio semitones');
      notes.addEventListener('change', () => {
        const list = notes.value.split(/[\s,]+/).filter(Boolean).map((n) => clamp(n, -96, 96)).slice(0, 8);
        t.notes = (list.length ? list : [0]).join(','); changed(); draw();
      });
      pitch.push(notes, number(t.frames, 1, 255, 'Calls per note', (v) => { t.frames = clamp(v, 1, 255); }));
    }
    if (t.kind === 'drum') pitch.push(number(t.total, -96, 96, 'Semitones above the note it starts', (v) => { t.total = clamp(v, -96, 96); }), number(t.per, -24, 24, 'Semitones fallen per call', (v) => { t.per = Math.round(Number(v) * 10) / 10; }, 0.1));
    if (t.kind === 'vib') pitch.push(number(t.depth, 0, 12, 'Depth, semitones', (v) => { t.depth = Math.max(0, Math.round(Number(v) * 100) / 100); }, 0.05), number(t.period, 1, 255, 'Period, calls', (v) => { t.period = clamp(v, 1, 255); }));
    box.append(row('Pitch', pitchPlot(t, changed, draw)), row('', ...pitch));
    // Filter.
    const f = p.filter;
    const modes = MODES.map((mode) => {
      const [symbol, title] = MODE_ICONS[mode];
      const on = make('button', { type: 'button', className: 'bit only', title }, icon(symbol));
      on.setAttribute('aria-label', title);
      on.setAttribute('aria-pressed', String(Boolean(f && f.modes.includes(mode))));
      on.addEventListener('click', () => {
        p.filter ??= { modes: [], cutoff: 1024, resonance: 0 };
        delete p.filter.routed;
        const at = p.filter.modes.indexOf(mode);
        if (at >= 0) p.filter.modes.splice(at, 1); else p.filter.modes = MODES.filter((m) => m === mode || p.filter.modes.includes(m));
        if (!p.filter.modes.length) p.filter = null;
        changed(); draw();
      });
      return on;
    });
    const filter = [...modes];
    if (f) filter.push(number(f.cutoff, 0, 2047, 'Cutoff, 0 to 2047', (v) => { f.cutoff = clamp(v, 0, 2047); }), number(f.resonance, 0, 15, 'Resonance, 0 to 15', (v) => { f.resonance = clamp(v, 0, 15); }));
    if (f?.routed) box.append(row('Filter', ...modes), row('', make('span', { className: 'muted fine', textContent: 'Through the filter, which the tune moves with the song and not with the note. A mode gives the instrument a filter of its own.' })));
    else if (f) box.append(row('Filter', filterPlot(f, changed, draw, chip)), row('', ...filter));
    else box.append(row('Filter', ...filter));
    if (f?.moving) {
      const m = f.moving, fix = make('button', { type: 'button', textContent: 'Hold it', title: 'Keep the cutoff where it starts for the whole note' });
      fix.addEventListener('click', () => { delete f.moving; changed(); draw(); });
      const told = m.kind === 'table' ? 'over ' + m.steps.length + ' calls to ' + clamp(m.steps[m.steps.length - 1] + f.cutoff - m.steps[0], 0, 2047) + (m.end?.kind === 'loop' ? ', over and over' : '') : 'by ' + m.step + ' per call';
      box.append(row('', make('span', { className: 'muted fine', textContent: 'The cutoff moves with the note, as the tune does: from the value above ' + told + '.' }), fix));
    }
    // The cut after the note-off.
    const cutOn = make('input', { type: 'checkbox', checked: Boolean(p.cut), title: 'Set the envelope registers some calls after the note-off, as some players end a note' });
    cutOn.setAttribute('aria-label', 'Cut after the note');
    cutOn.addEventListener('change', () => { p.cut = cutOn.checked ? { calls: 0, value: 0 } : null; changed(); draw(); });
    const cut = [cutOn];
    if (p.cut) cut.push(number(p.cut.calls, 0, 255, 'Calls after the note-off', (v) => { p.cut.calls = clamp(v, 0, 255); }),
      make('span', { className: 'muted fine', textContent: 'envelope' }), hexInput(p.cut.value, 4, 'Envelope registers then, in hex: attack, decay, sustain, release', (v) => { p.cut.value = v; }));
    box.append(row('After the note', ...cut));
  }
  draw();
  return box;
}
