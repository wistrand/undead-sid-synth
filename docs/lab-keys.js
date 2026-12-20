// The lab's keyboard: plays one of the tune's instruments as the front page's synth plays it
// (docs/player-worklet.js and the synth_* exports of crates/sid-web/src/lib.rs), with the
// values and register program the analyzer gives for it (notes_instruments in
// crates/sid-lab/src/lib.rs). It has an audio context of its own, made for quick answers,
// and sends the page its chip's registers while it sounds, for the register views.
const VERSION = new URL(import.meta.url).searchParams.get('v') || '';

// Computer keys by position, with their semitone above the base: the two rows trackers use,
// as the panel has them (NOTE_KEYS in crates/sid-editor/src/ui.rs).
const NOTE_KEYS = new Map([
  ['KeyZ', 0], ['KeyS', 1], ['KeyX', 2], ['KeyD', 3], ['KeyC', 4], ['KeyV', 5], ['KeyG', 6], ['KeyB', 7], ['KeyH', 8], ['KeyN', 9],
  ['KeyJ', 10], ['KeyM', 11], ['Comma', 12], ['KeyL', 13], ['Period', 14], ['Semicolon', 15], ['Slash', 16],
  ['KeyQ', 12], ['Digit2', 13], ['KeyW', 14], ['Digit3', 15], ['KeyE', 16], ['KeyR', 17], ['Digit5', 18], ['KeyT', 19],
  ['Digit6', 20], ['KeyY', 21], ['Digit7', 22], ['KeyU', 23], ['KeyI', 24], ['Digit9', 25], ['KeyO', 26], ['Digit0', 27], ['KeyP', 28],
]);
const LOWEST_BASE = 12, HIGHEST_BASE = 96;
const SPAN = 25;   // keys drawn: two octaves and the C above
const NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const BLACK = [1, 3, 6, 8, 10];

// els: card, on, down, up, base, what, piano. model() is 1 for the 8580. volume() 0 to 1.
// chip(registers, envelopes) gets the keyboard's chip while it sounds, chip(null) after.
// first() has the page choose its first instrument, for keys played with none chosen.
export function start({ els, model, volume, chip, first }) {
  let data = null;            // the instruments: { count, model, filter, patches }
  let chosen = -1, name = '', shift = 0;
  let edit = null;            // the page's held register bits: { keep, set }
  let base = 48;              // the note the Z key and the leftmost key play
  let context = null, node = null, gain = null, starting = null, ready = false;
  let measures = null;        // its sound for the page's views: { wave, spectrum, rate }
  let last = null;            // the state sent last, to let its keys go when no instrument is left
  let sounding = false;
  const held = new Map();     // note played -> how many hold it (a key and a pointer may both)
  const byKey = new Map();    // computer key -> note it played
  const byPointer = new Map();

  function words() {
    const words = new Uint32Array(4);
    for (const note of held.keys()) if (note >= 0 && note < 128) words[note >> 5] |= 1 << (note & 31);
    return [...words];
  }
  // The instrument's values, with the page's chip and its held filter bits.
  function values() {
    const patch = data.patches[chosen], values = Float64Array.from(patch.values);
    values[data.model] = model() ? 1 : 0;
    if (edit && data.filter) {
      const [cutoff, resonance, low, band, high, ...routes] = data.filter;
      const plain = (index, top) => Math.round(values[index] * top);
      const apply = (register, value) => value & edit.keep[register] | edit.set[register];
      const cut = plain(cutoff, 2047);
      const cutNow = apply(22, cut >> 3) << 3 | apply(21, cut & 7) & 7;
      values[cutoff] = cutNow / 2047;
      const r23 = apply(23, plain(resonance, 15) << 4 | routes.reduce((bits, index, voice) => bits | plain(index, 1) << voice, 0));
      values[resonance] = (r23 >> 4) / 15;
      routes.forEach((index, voice) => { values[index] = r23 >> voice & 1; });
      const r24 = apply(24, plain(low, 1) << 4 | plain(band, 1) << 5 | plain(high, 1) << 6);
      values[low] = r24 >> 4 & 1; values[band] = r24 >> 5 & 1; values[high] = r24 >> 6 & 1;
    }
    return values;
  }
  function send() {
    if (!ready) return;
    if (chosen < 0 || !data?.patches[chosen]) {
      // Another tune, or none chosen: what still sounds is let go, with the instrument it had.
      if (last && last.keys.some(Boolean)) node.port.postMessage(last = { ...last, keys: [0, 0, 0, 0] });
      return;
    }
    node.port.postMessage(last = { type: 'state', values: values(), keys: words(), program: Uint8Array.from(data.patches[chosen].program) });
  }

  function audio() {
    starting ??= (async () => {
      context = new AudioContext({ latencyHint: 'interactive' });
      const [answer] = await Promise.all([fetch('undead_sid.wasm?v=' + VERSION), context.audioWorklet.addModule('player-worklet.js?v=' + VERSION)]);
      if (!answer.ok) throw new Error('undead_sid.wasm: ' + answer.status);
      const bytes = await answer.arrayBuffer();
      node = new AudioWorkletNode(context, 'undead-sid', { numberOfInputs: 0, outputChannelCount: [2] });
      gain = context.createGain();
      gain.gain.value = volume();
      node.connect(gain).connect(context.destination);
      // As the page measures the tune's sound (lab.js, audio()): before the volume.
      const wave = context.createAnalyser(), spectrum = context.createAnalyser();
      spectrum.fftSize = 4096;
      spectrum.smoothingTimeConstant = 0.5;
      spectrum.minDecibels = -90; spectrum.maxDecibels = -15;
      node.connect(wave);
      node.connect(spectrum);
      measures = { wave, spectrum, rate: context.sampleRate };
      await new Promise((resolve, reject) => {
        node.port.onmessage = (e) => e.data.type === 'ready' ? resolve() : reject(new Error(e.data.text));
        node.port.postMessage({ type: 'wasm', bytes });
      });
      node.port.onmessage = (e) => heard(e.data);
      ready = true;
      send();
    })();
    starting.catch((err) => { starting = null; say('The keyboard cannot play: ' + err.message + '.'); });
    if (context?.state === 'suspended') context.resume();
    return starting;
  }

  // The chip as it sounds, while a note is held or still dies away.
  function heard(m) {
    if (m.type === 'stopped') { say('The keyboard stopped: ' + m.text + '.'); return; }
    if (m.type !== 'monitor') return;
    const registers = m.chips.subarray(0, 25), envelopes = m.chips.subarray(25, 28);
    const now = held.size > 0 || envelopes.some((level) => level > 0);
    if (now) chip(registers, envelopes);
    else if (sounding) chip(null);
    sounding = now;
  }

  // With none chosen, the page's first instrument: it then tells which (choose, below).
  function usable() {
    if (chosen < 0 && data?.patches.length) first();
    return chosen >= 0;
  }
  function press(note) {
    if (!usable()) return;
    held.set(note, (held.get(note) || 0) + 1);
    paint();
    audio();
    send();
  }
  function release(note) {
    const count = held.get(note);
    if (!count) return;
    if (count > 1) held.set(note, count - 1); else held.delete(note);
    paint();
    send();
  }
  function releaseAll() {
    held.clear(); byKey.clear(); byPointer.clear();
    paint();
    send();
  }
  // The note a key of the keyboard plays: moved as the page moves the instrument.
  const played = (key) => Math.max(0, Math.min(127, key + shift));

  // ---- the keys on the page ----
  const keys = [];
  function build() {
    els.piano.replaceChildren();
    keys.length = 0;
    const whites = [];
    for (let i = 0; i < SPAN; i++) if (!BLACK.includes(i % 12)) whites.push(i);
    const width = 100 / whites.length;
    for (let i = 0; i < SPAN; i++) {
      const black = BLACK.includes(i % 12);
      const key = document.createElement('button');
      key.type = 'button';
      key.tabIndex = -1;
      key.className = black ? 'black' : 'white';
      const left = black ? (whites.indexOf(i - 1) + 1) * width - width * 0.3 : whites.indexOf(i) * width;
      key.style.left = left + '%';
      key.style.width = (black ? width * 0.6 : width) + '%';
      key.dataset.offset = String(i);
      if (i % 12 === 0) key.append(document.createElement('span'));
      els.piano.append(key);
      keys.push(key);
    }
    label();
  }
  function label() {
    keys.forEach((key, i) => {
      const note = base + i;
      key.setAttribute('aria-label', NAMES[note % 12] + (Math.floor(note / 12) - 1));
      if (key.firstChild) key.firstChild.textContent = 'C' + (Math.floor(note / 12) - 1);
    });
    els.base.textContent = 'C' + (Math.floor(base / 12) - 1);
    paint();
  }
  function paint() {
    keys.forEach((key, i) => key.classList.toggle('down', held.has(played(base + i))));
  }
  const keyAt = (event) => {
    const target = document.elementFromPoint(event.clientX, event.clientY);
    return target && els.piano.contains(target) ? Number(target.closest('button')?.dataset.offset ?? NaN) : NaN;
  };
  els.piano.addEventListener('pointerdown', (event) => {
    const at = keyAt(event);
    if (Number.isNaN(at) || !usable()) return;
    event.preventDefault();
    els.piano.setPointerCapture(event.pointerId);
    const note = played(base + at);
    byPointer.set(event.pointerId, note);
    press(note);
  });
  els.piano.addEventListener('pointermove', (event) => {
    if (!byPointer.has(event.pointerId)) return;
    const at = keyAt(event);
    const note = Number.isNaN(at) ? -1 : played(base + at), was = byPointer.get(event.pointerId);
    if (note === was) return;
    release(was);
    byPointer.set(event.pointerId, note);
    if (note >= 0) press(note);
  });
  for (const type of ['pointerup', 'pointercancel']) els.piano.addEventListener(type, (event) => {
    if (!byPointer.has(event.pointerId)) return;
    release(byPointer.get(event.pointerId));
    byPointer.delete(event.pointerId);
  });

  // ---- computer keys, while they are switched on ----
  let typing = false;
  function setTyping(on) {
    typing = on;
    els.on.setAttribute('aria-pressed', String(on));
    els.card.classList.toggle('typing', on);
    if (!on) { for (const note of byKey.values()) release(note); byKey.clear(); }
  }
  els.on.addEventListener('click', () => { if (!typing) usable(); setTyping(!typing); });
  // Before the page's own keys: while on, the letters play notes and nothing else.
  document.addEventListener('keydown', (event) => {
    if (!typing || event.ctrlKey || event.metaKey || event.altKey) return;
    // Not while text is typed; a slider or a menu that has the focus takes no letters here.
    if (event.target.closest?.('textarea, input:not([type=range]):not([type=checkbox]):not([type=radio]):not([type=button])')) return;
    if (event.code === 'Escape') setTyping(false);
    else if (event.code === 'Minus' || event.code === 'Equal') { if (!event.repeat) octave(event.code === 'Minus' ? -12 : 12); }
    else if (NOTE_KEYS.has(event.code)) {
      if (!event.repeat && !byKey.has(event.code)) { const note = played(base + NOTE_KEYS.get(event.code)); byKey.set(event.code, note); press(note); }
    } else return;
    event.preventDefault();
    event.stopImmediatePropagation();
  }, true);
  document.addEventListener('keyup', (event) => {
    if (!byKey.has(event.code)) return;
    release(byKey.get(event.code));
    byKey.delete(event.code);
  }, true);
  addEventListener('blur', releaseAll);

  function octave(by) {
    base = Math.max(LOWEST_BASE, Math.min(HIGHEST_BASE, base + by));
    label();
  }
  els.down.addEventListener('click', () => octave(-12));
  els.up.addEventListener('click', () => octave(12));

  function say(text) { els.what.textContent = text; els.what.title = text; }
  function tell() {
    const usable = Boolean(data && chosen >= 0 && data.patches[chosen]);
    els.card.classList.toggle('off', !usable);
    if (!data) say('once the notes are found');
    else if (!usable) say('the first instrument, or the one chosen');
    else say(name + (shift ? ', moved ' + (shift > 0 ? '+' : '') + shift : ''));
  }

  build();
  tell();
  return {
    // The analyzer's instruments, or null when there are none (another tune).
    instruments(made) {
      data = made;
      chosen = -1;
      releaseAll();
      tell();
    },
    // The instrument the keys play, its name, and how far the page moves it in semitones.
    choose(index, label, by = 0) {
      if (index === chosen && label === name && by === shift) return;
      if (index !== chosen) releaseAll();
      chosen = index; name = label; shift = by;
      paint();
      tell();
      send();
    },
    // An instrument as edited, or as the analyzer made it again: { values, program }.
    replace(index, made) {
      if (!data?.patches[index]) return;
      data.patches[index] = made;
      if (index === chosen) send();
    },
    // The page's held register bits: its filter holds apply to the keys too.
    edit(made) { edit = made; send(); },
    model() { send(); },
    volume(value) { if (gain) gain.gain.value = value; },
    // Its sound, measured, once it has played: { wave, spectrum, rate }.
    sound() { return measures; },
  };
}
