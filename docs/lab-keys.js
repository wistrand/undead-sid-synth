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

// els: card, on, midi, push (the Push's bar), scale, root, mode, down, up, base, what, piano. model() is 1 for the 8580. volume() 0 to 1.
// chip(registers, envelopes) gets the keyboard's chip while it sounds, chip(null) after.
// first() has the page choose its first instrument, for keys played with none chosen.
// step(by) has it choose the instrument by places after (or before) the one chosen.
// grab(note, on), if given, is asked first with every note pressed and told of every note let go
// (note -1: all of them): where it answers true the page plays the note itself (its grains)
// and the keyboard's own chip does not.
// For the notes the page plays itself, a MIDI key's touch is the note's own: grab's third and
// fourth arguments are its level (from the velocity, 1 without one) and its pitch in cents from
// MIDI note 0, its fifth the pressure on it (0 to 1, -1 none heard); shape(note, level, cents,
// pressure), if given, is told when a bend or a pressure changes them while the note is held. wheel(0 to 1), if given, is the modulation wheel (CC 1).
// slide(note, 0 to 1), if given, is where a finger is along its key (CC 74, MPE's third way
// to shape a note), told for a grabbed note when it is known and when it moves.
export function start({ els, model, volume, chip, first, step, grab, shape, wheel, slide, loud }) {
  let data = null;            // the instruments: { count, model, filter, patches }
  let chosen = -1, name = '', shift = 0;
  let edit = null;            // the page's held register bits: { keep, set }
  let base = 48;              // the note the Z key and the leftmost key play
  let context = null, node = null, gain = null, starting = null, ready = false;
  let measures = null;        // its sound for the page's views: { wave, spectrum, rate }
  let last = null;            // the state sent last, to let its keys go when no instrument is left
  let sounding = false;
  const held = new Map();     // note played -> how many hold it (a key and a pointer may both)
  const taken = new Set();    // those of them the page plays itself (grab)
  const byKey = new Map();    // computer key -> note it played
  const byPointer = new Map();
  const byMidi = new Map();   // a MIDI channel and note -> note played
  // A MIDI keyboard's pitch wheel (a Push's touch strip), -8192 to 8191, and its pressure, 0 to
  // 1: the pressure opens the filter from the instrument's cutoff. All voices alike: the synth
  // has one bend, and the chip one filter.
  let bendAt = 0, pressure = 0;
  // A grabbed note's own touch. MIDI gives each channel a bend and a pressure, and each key a
  // pressure; an MPE instrument (a Push 3 with MPE on) plays every finger on a channel of its
  // own, so that these are the finger's. 'touch': a note played from MIDI -> its channel and
  // velocity. A bend's range in semitones is what the instrument says (RPN 0); unsaid, 2, and
  // 48 on an MPE instrument's note channels, as MPE has it. MPE is known from its own
  // message (RPN 6) or from notes held on two channels at once; until then a first finger's
  // bend is read with the range of 2.
  const touch = new Map(), keyPress = new Map();
  const bends = new Float32Array(16), presses = new Float32Array(16).fill(-1), ranges = new Float32Array(16).fill(-1), rpn = new Int16Array(16).fill(-1);
  let mpe = false;
  const noteChannels = new Set();   // channels other than the first that played a note
  // Whether the keyboard's own chip plays a held note, or none is held at all.
  const mine = () => !taken.size || held.size > taken.size;
  // CC 74 for each channel, -1 not heard.
  const slides = new Float32Array(16).fill(-1);
  const slid = (note) => { const it = touch.get(note); if (slide && it && taken.has(note) && slides[it.channel] >= 0) slide(note, slides[it.channel]); };
  const range = (channel) => (ranges[channel] >= 0 ? ranges[channel] : mpe && channel > 0 ? 48 : 2);
  // The level from 0.25 for the softest key to 1; no MIDI, 1. The pressure apart, 0 to 1, -1
  // while none was heard for the note: what it does is the page's to say.
  function levelOf(note) {
    const it = touch.get(note);
    return it ? 0.25 + 0.75 * it.velocity / 127 : 1;
  }
  function pressOf(note) {
    const it = touch.get(note);
    return !it ? -1 : keyPress.has(note) ? keyPress.get(note) : presses[it.channel];
  }
  function centsOf(note) {
    const it = touch.get(note);
    if (!it) return note * 100;
    // On an MPE instrument channel 1 is the whole instrument's: its bend moves every note.
    const all = mpe && it.channel > 0 ? bends[0] / 8192 * range(0) : 0;
    return Math.round((note + bends[it.channel] / 8192 * range(it.channel) + all) * 100);
  }
  const reshape = (channel) => { if (shape) for (const note of taken) { const it = touch.get(note); if (it && (channel < 0 || it.channel === channel || (mpe && channel === 0))) shape(note, levelOf(note), centsOf(note), pressOf(note)); } };
  const untouch = () => { touch.clear(); keyPress.clear(); bends.fill(0); presses.fill(-1); slides.fill(-1); mpe = false; noteChannels.clear(); };
  // An Ableton Push's output, for its pads' lights, and what each pad shows (-1 not known).
  // Palette indices of the Push's own colors: 17 a dark cyan (picked on the user's Push 3,
  // 2026-12-20) for the key's notes, 122 white for the scale's others, 125 blue, 126 green.
  const PUSH = /ableton push/i, PAD_OFF = 0, PAD_C = 17, PAD_SCALE = 122, PAD_DOWN = 126;
  let pushOut = null;
  const shown = new Array(64).fill(-1);
  const buttonsShown = {};    // CC -> value sent to its button's light
  // As Live's Push, which starts in key, C major, rows a fourth apart (Ableton's Push pages,
  // 2026-12-20): "in key" plays the scale's notes only, a row as many of them above the one
  // below as make a fourth; "chromatic" plays every note, a row five semitones up, and lights
  // only the scale's.
  const SCALES = [
    ['major', 'Major', [0, 2, 4, 5, 7, 9, 11]],
    ['minor', 'Minor', [0, 2, 3, 5, 7, 8, 10]],
    ['dorian', 'Dorian', [0, 2, 3, 5, 7, 9, 10]],
    ['mixolydian', 'Mixolydian', [0, 2, 4, 5, 7, 9, 10]],
    ['lydian', 'Lydian', [0, 2, 4, 6, 7, 9, 11]],
    ['phrygian', 'Phrygian', [0, 1, 3, 5, 7, 8, 10]],
    ['harmonic', 'Harmonic minor', [0, 2, 3, 5, 7, 8, 11]],
    ['pentaMajor', 'Major pentatonic', [0, 2, 4, 7, 9]],
    ['pentaMinor', 'Minor pentatonic', [0, 3, 5, 7, 10]],
    ['blues', 'Blues', [0, 3, 5, 6, 7, 10]],
  ];
  const CHROMATIC = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
  // The scale's notes below a fourth: how many of them a row moves.
  const rowOf = (steps) => Math.max(1, steps.filter((step) => step < 5).length);
  const layout = { name: 'major', root: 0, inKey: true, scale: SCALES[0][2], steps: SCALES[0][2], row: 3 };
  // What was sent to the pads and when: a Push that sends it back (as one did, 2026-12-20,
  // playing every lit pad and lighting it again without end) has its lights left off.
  const sent = new Map();     // note << 8 | color -> time sent
  let echoes = false, echoTimes = [];
  const ECHO_MS = 2000;   // how long after a light was sent the same bytes coming in are taken for it
  const deaf = new Set();   // inputs that gave the lights back, by id: not heard again

  function words() {
    const words = new Uint32Array(4);
    // Not the notes the page plays itself (grab): any later message, a pad's pressure or
    // bend among them, sends the keys again, and this chip then played those notes too,
    // under the grains (the user's Push 3, 2026-12-27).
    for (const note of held.keys()) if (note >= 0 && note < 128 && !taken.has(note)) words[note >> 5] |= 1 << (note & 31);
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
    if (pressure > 0 && data.filter) values[data.filter[0]] += pressure * 0.85 * (1 - values[data.filter[0]]);
    if (data.bend && data.bend[0] >= 0) values[data.bend[0]] = (bendAt + 8192) / 16383;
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
    // A note the page took is not this chip's: its sound is the page's then.
    const now = held.size > taken.size || envelopes.some((level) => level > 0);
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
    if (grab?.(note, true, levelOf(note), centsOf(note), pressOf(note))) { taken.add(note); held.set(note, (held.get(note) || 0) + 1); slid(note); paint(); return; }
    if (!usable()) return;
    held.set(note, (held.get(note) || 0) + 1);
    paint();
    audio();
    send();
  }
  function release(note) {
    const count = held.get(note);
    if (!count) return;
    if (count > 1) held.set(note, count - 1); else { held.delete(note); taken.delete(note); touch.delete(note); keyPress.delete(note); grab?.(note, false); }
    paint();
    send();
  }
  function releaseAll() {
    grab?.(-1, false);
    taken.clear(); touch.clear(); keyPress.clear();
    held.clear(); byKey.clear(); byPointer.clear(); byMidi.clear();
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
    lights();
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

  // ---- a MIDI keyboard (Web MIDI), once switched on ----
  // Its notes are played as they are, moved as the page moves the instrument; velocity is
  // not used, as the chip has none. Every input is heard, also one connected later, but the
  // browser's own ports and a Push's other ports than its Live Port (heardInputs, below).
  let midi = null, midiOn = false;
  // What came in, for the page to show (midiInfo): counts by kind, the controllers seen, and
  // the last messages as they were, with their port.
  const seen = { counts: {}, controllers: new Set(), last: [], ports: new Set() };
  const KINDS = { 0x80: 'note off', 0x90: 'note on', 0xA0: 'key pressure', 0xB0: 'controller', 0xC0: 'program', 0xD0: 'channel pressure', 0xE0: 'bend' };
  function midiMessage(event) {
    if (!midiOn) return;
    const [status, note, velocity] = event.data;
    if (status < 0xF0) {
      const name = KINDS[status & 0xF0], port = (event.currentTarget ?? event.target)?.name || '?';
      seen.counts[name] = (seen.counts[name] || 0) + 1;
      if ((status & 0xF0) === 0xB0) seen.controllers.add(note);
      seen.ports.add(port);
      seen.last.push(port + ': ' + [...event.data].map((byte) => byte.toString(16).toUpperCase().padStart(2, '0')).join(' ') + '  ' + name + ', channel ' + ((status & 0x0F) + 1));
      if (seen.last.length > 8) seen.last.shift();
    }
    const kind = status & 0xF0, push = isPush(event.currentTarget ?? event.target);
    // A Push's pads are notes 36 to 99 whatever they show; its other notes are touches of its
    // encoders, which play nothing here.
    if (push && (kind === 0x90 || kind === 0x80) && (note < 36 || note > 99)) return;
    // A light sent a moment ago, back as a note: the browser's own port, or a Midi Through, or a
    // port the browser mixed up, gives everything back (the Push itself echoes nothing). Three
    // within a second are a loop, and the lights stop; one alone may be a real pad or key that
    // happened to match, and is played.
    // A light that is off is sent as velocity 0, and so is a pad let go: never an echo, and
    // harmless if it were one.
    // Such a note is never played, also the first: played, it lights its pad, the light comes
    // back, and a held pad sounds again and again (the user's Push 3, 2026-12-27). The cost is
    // a real pad struck within two seconds of its light changing, with the light's number as
    // its velocity: one hit in a hundred or so of those.
    if (kind === 0x90 && velocity > 0 && performance.now() - (sent.get(note << 8 | velocity) ?? -1e9) < ECHO_MS) {
      if (echoes) return;
      const now = performance.now(), port = event.currentTarget ?? event.target;
      echoTimes = echoTimes.filter((t) => now - t < 1000).concat(now);
      if (echoTimes.length < 3) return;
      {
        echoTimes = [];
        // Back on another port than the Push's own: that port is the mirror, and it is no
        // longer heard; the lights stay. Back on the Push's port, the lights go.
        if (port && !push) {
          deaf.add(port.id);
          listen();
          say('"' + (port.name || 'A MIDI port') + '" gives back what is sent to the Push, so it is no longer heard.');
          return;
        }
        echoes = true;
        booting = 0;
        if (pushOut) lights(true);
        pushOut = null;
        say('The lights sent to the Push came back as notes on "' + (port?.name || '?') + '" (note ' + note + ', ' + velocity + '), so they are left off. Reloading the page with the Push connected may help.');
        return;
      }
    }
    const key = (push ? 16 : status & 0x0F) << 7 | note;
    if (kind === 0x90 && velocity > 0) {
      if (byMidi.has(key)) release(byMidi.get(key));
      const sound = played(push ? padNote(note - 36) : note), channel = status & 0x0F;
      byMidi.set(key, sound);
      // Notes held on two channels at once: an MPE instrument that did not say so.
      // So are notes on three channels over time, and a Push's pad on another channel than
      // the first: it plays one finger at a time on a channel of its own too (the user's
      // Push 3 sent a lone pad on channel 16, 2026-12-27), and without this its bend was read
      // with a keyboard's range.
      if (channel > 0) noteChannels.add(channel);
      if (!mpe && channel > 0 && (push || noteChannels.size >= 3 || [...touch.values()].some((it) => it.channel > 0 && it.channel !== channel))) mpe = true;
      // The channel's bend, pressure and slide are kept as they are: an MPE instrument sends a
      // finger's first values before its note, and they are this note's.
      touch.set(sound, { channel, velocity });
      press(sound);
    } else if (kind === 0x80 || kind === 0x90) {
      if (byMidi.has(key)) { release(byMidi.get(key)); byMidi.delete(key); }
    } else if (kind === 0xE0) {
      // The keyboard's own chip has the bend and the pressure only while it plays a note
      // itself: with every held note the page's (grains), they are those notes' alone, and
      // the chip's filter, which the Filter card then shows, stays where it was.
      bendAt = mine() ? (velocity << 7 | note) - 8192 : 0;
      bends[status & 0x0F] = (velocity << 7 | note) - 8192;
      reshape(status & 0x0F);
      send();
    } else if (kind === 0xD0 || kind === 0xA0) {
      // Channel pressure, or a key's: the last one heard.
      const pressed = (kind === 0xD0 ? note : velocity) / 127;
      pressure = mine() ? pressed : 0;
      if (kind === 0xD0) { presses[status & 0x0F] = pressed; reshape(status & 0x0F); }
      else if (byMidi.has(key)) { const sound = byMidi.get(key); keyPress.set(sound, pressed); if (shape && taken.has(sound)) shape(sound, levelOf(sound), centsOf(sound), pressOf(sound)); }
      send();
    } else if (kind === 0xB0 && performance.now() - (sent.get(0x10000 | note << 8 | velocity) ?? -1e9) < ECHO_MS) {
      // A button's light back as the button: a lit one has the value of a press, and would
      // step the instrument or the octave.
    } else if (push && kind === 0xB0 && PUSH_BUTTONS[note]) {
      // A Push's buttons (CC, 127 pressed, 0 let go) and its large wheel (CC 70: 127 a step
      // counterclockwise, 1 a step clockwise: tried on the user's Push 3, 2026-12-20, the other way
      // round from https://github.com/wistrand/chromavox's notes).
      const [what, by] = PUSH_BUTTONS[note];
      const ticks = note === 70 ? (velocity >= 64 ? -1 : 1) : velocity > 0 ? by : 0;
      if (!ticks) return;
      if (what === 'instrument') step?.(note === 70 ? ticks : by);
      else octave(by);
    } else if (kind === 0xB0 && (push ? note === 79 : note === 7)) {
      // The volume: a keyboard's CC 7 says where it stands; a Push's volume knob (CC 79) says
      // steps, 1 up clockwise and 127 down, as its large wheel does (inferred from that one,
      // which was tried; chromavox's notes have it the other way round).
      if (push) loud?.(velocity < 64 ? velocity : velocity - 128, true); else loud?.(velocity / 127, false);
    } else if (kind === 0xB0 && note === 74 && (!push || (status & 0x0F) > 0)) {
      // A Push's CC 74 on channel 1 is one of its encoders (inferred; not tried).
      const channel = status & 0x0F;
      slides[channel] = velocity / 127;
      for (const sound of taken) if (touch.get(sound)?.channel === channel) slid(sound);
    } else if (kind === 0xB0 && note === 1) {
      wheel?.(velocity / 127);
    } else if (kind === 0xB0 && !push && (note === 101 || note === 100)) {
      // A registered parameter is chosen: both numbers zero is the bend's range, 0 and 6 MPE itself.
      const channel = status & 0x0F;
      if (note === 101) rpn[channel] = velocity ? -1 : 0; else if (rpn[channel] >= 0 || velocity === 127) rpn[channel] = velocity === 127 ? -1 : velocity;
    } else if (kind === 0xB0 && !push && note === 6 && rpn[status & 0x0F] >= 0) {
      const channel = status & 0x0F;
      if (rpn[channel] === 0) {
        // Said on one note channel of an MPE instrument, it is said for all of them.
        if (mpe && channel > 0) ranges.fill(velocity, 1); else ranges[channel] = velocity;
        reshape(-1);
      } else if (rpn[channel] === 6 && channel === 0) { mpe = velocity > 0; reshape(-1); }
    } else if (kind === 0xB0 && (note === 120 || note === 123)) {
      // All sound off, all notes off.
      for (const sound of byMidi.values()) release(sound);
      byMidi.clear();
    }
  }
  // ---- an Ableton Push: its pads laid out as Live lays them out, and lit ----
  // Without Live the pads send their place, 36 at the bottom left to 99 at the top right; the
  // layout Live shows is Live's, so the page makes it (layout, above), as
  // https://github.com/wistrand/chromavox does. The lights go to the Push's Live Port in its
  // own palette: no SysEx, so no other question from the browser.
  // The Push's buttons used here, by CC: up and down and the large wheel choose the
  // instrument, as the list has it; the octave buttons move the pads and the keys an octave.
  const PUSH_BUTTONS = { 46: ['instrument', -1], 47: ['instrument', 1], 70: ['instrument', 0], 54: ['octave', -12], 55: ['octave', 12] };
  const LIT_BUTTONS = [46, 47, 54, 55];
  const isPush = (port) => Boolean(port && PUSH.test(port.name || ''));
  // A layout as Live's "in key" one: a row is as many of the scale's notes above the one below
  // as make a fourth, so each row starts a fourth higher (chromatic: five semitones).
  const degreeOf = (pad) => (pad >> 3) * layout.row + (pad & 7);
  const padNote = (pad) => {
    const degree = degreeOf(pad), steps = layout.steps;
    return base + layout.root + Math.floor(degree / steps.length) * 12 + steps[degree % steps.length];
  };
  // The lab's logo (docs/logo.svg) on the pads when a Push is found: the square fills in, the
  // pulse wave is traced across it as a scope draws it, then the pads take their layout. In
  // the Push's own palette, so blue for the logo's violet and dark for its lines.
  const LOGO_ROWS = [   // from the top; # the wave, - the line before it, . the square
    ' ...... ',
    '........',
    '..###.##',
    '..#.#.#.',
    '--#.#.#.',
    '....###.',
    '........',
    ' ...... ',
  ];
  const LOGO_PATH = [[4, 0], [4, 1], [4, 2], [3, 2], [2, 2], [2, 3], [2, 4], [3, 4], [4, 4], [5, 4], [5, 5], [5, 6], [4, 6], [3, 6], [2, 6], [2, 7]];
  const PAD_LOGO = 125, PAD_HEAD = 122;
  let booting = 0;   // the boot running, by number; 0 for none
  function pad(at, color) {
    if (!pushOut || shown[at] === color) return;
    shown[at] = color;
    sent.set((36 + at) << 8 | color, performance.now());
    try { pushOut.send([0x90, 36 + at, color]); } catch { pushOut = null; }
  }
  const padAt = (row, col) => (7 - row) * 8 + col;
  function boot() {
    const mine = ++booting;
    const steps = [];
    for (let at = 0; at < 64; at++) steps.push(() => pad(at, PAD_OFF));
    // The square, from the middle out.
    for (let ring = 0; ring < 4; ring++) steps.push(() => {
      for (let row = 0; row < 8; row++) for (let col = 0; col < 8; col++) {
        if (Math.max(Math.abs(row - 3.5), Math.abs(col - 3.5)) <= ring + 0.5 && LOGO_ROWS[row][col] !== ' ') pad(padAt(row, col), PAD_LOGO);
      }
    });
    // The line and the wave, traced with a bright head.
    LOGO_PATH.forEach(([row, col], i) => steps.push(() => {
      pad(padAt(row, col), PAD_HEAD);
      if (i > 0) pad(padAt(...LOGO_PATH[i - 1]), PAD_OFF);
    }));
    steps.push(() => pad(padAt(...LOGO_PATH[LOGO_PATH.length - 1]), PAD_OFF));
    const times = steps.map((_, i) => i < 64 ? 0 : i < 68 ? 90 : 45);
    times[times.length - 1] = 45;
    let i = 0;
    const next = () => {
      if (mine !== booting || !pushOut) return;
      while (i < steps.length) {
        steps[i++]();
        if (times[i - 1]) return setTimeout(next, times[i - 1]);
      }
      // Held, then the layout.
      setTimeout(() => { if (mine !== booting) return; booting = 0; lights(); }, 900);
    };
    next();
  }
  function lights(off = false) {
    if (!pushOut || (booting && !off)) return;
    if (off) booting = 0;
    for (let pad = 0; pad < 64; pad++) {
      const note = padNote(pad), sound = played(note);
      const step = ((note - base - layout.root) % 12 + 12) % 12;
      const color = off || sound > 127 ? PAD_OFF : held.has(sound) ? PAD_DOWN : step === 0 ? PAD_C : layout.scale.includes(step) ? PAD_SCALE : PAD_OFF;
      if (color === shown[pad]) continue;
      shown[pad] = color;
      sent.set((36 + pad) << 8 | color, performance.now());
      try { pushOut.send([0x90, 36 + pad, color]); } catch { pushOut = null; return; }
    }
    // The buttons that do something here, lit white (a button's light takes its CC's value).
    for (const cc of LIT_BUTTONS) {
      const value = off ? 0 : 127;
      if (buttonsShown[cc] === value) continue;
      buttonsShown[cc] = value;
      sent.set(0x10000 | cc << 8 | value, performance.now());
      try { pushOut.send([0xB0, cc, value]); } catch { pushOut = null; return; }
    }
  }
  // Which inputs are heard. Never the browser's own ports: Firefox on Linux shows its output
  // as an input too once it is open, so whatever the page sends came back (aconnect,
  // 2026-12-20). Of a Push, only its Live Port when it has one: it sends every pad on its
  // User Port as well, which would play each note twice.
  const OWN = /^(webmidi|input connection|output connection)/i;
  function heardInputs() {
    const all = [...midi.inputs.values()].filter((input) => !OWN.test(input.name || '') && input.state !== 'disconnected' && !deaf.has(input.id));
    const live = all.some((input) => isPush(input) && /live port/i.test(input.name));
    return all.filter((input) => !live || !isPush(input) || /live port/i.test(input.name));
  }
  function listen() {
    const names = [];
    const heard = heardInputs();
    for (const input of midi.inputs.values()) {
      input.onmidimessage = heard.includes(input) ? midiMessage : null;
      if (heard.includes(input)) names.push(input.name || 'an input');
    }
    // The Push's output of the same name as an input of it, for the lights.
    const pushInputs = heard.filter(isPush).map((input) => input.name);
    const out = midiOn && !echoes ? [...midi.outputs.values()].find((output) => isPush(output) && output.state !== 'disconnected' && pushInputs.includes(output.name)) ?? null : null;
    if (out !== pushOut) {
      if (pushOut) lights(true);
      pushOut = out;
      shown.fill(-1);
      for (const cc in buttonsShown) delete buttonsShown[cc];
      // Opened at once: Firefox opens an output on its first message otherwise, and one kept
      // from before the Push was switched off and on was seen to send nowhere (aconnect,
      // 2026-12-20).
      if (pushOut) { pushOut.open?.().catch?.(() => {}); boot(); }
    }
    if (els.push) els.push.hidden = !(midiOn && pushInputs.length);
    // A Push heard but not reached says so, with the outputs the browser gives.
    if (midiOn && !echoes && pushInputs.length && !pushOut) {
      const outputs = [...midi.outputs.values()].map((output) => (output.name || '?') + ' (' + output.state + ', ' + output.connection + ')');
      // Firefox on Linux lost the Push's output once it was switched off and on, and found it
      // again only when Firefox itself was restarted (2026-12-20).
      say('The Push is heard but its lights cannot be reached; restarting the browser may help. Outputs: ' + (outputs.join(', ') || 'none') + '.');
    }
    els.midi.title = midiOn ? (names.length ? 'Playing from ' + names.join(', ') + '. Click to stop.' : 'No MIDI keyboard is connected; one connected now is heard.') : 'Play the keys from a MIDI keyboard connected to this computer. The browser asks first.';
  }
  // Notes held from the pads are let go when their pads are to play others.
  function releasePads() {
    for (const [key, note] of [...byMidi]) if (key >> 7 === 16) { release(note); byMidi.delete(key); }
  }
  // One page at a time plays from MIDI: every open page hears the same keyboard, and two of
  // them play each note twice, a moment apart, which sounds like voices beating against each
  // other while each page shows one clean note. The page switched on last has it.
  let others = null;
  try {
    others = new BroadcastChannel('undead-sid-lab-midi');
    others.onmessage = () => {
      if (!midiOn) return;
      setMidi(false, true);
      say('MIDI is now played by another open page of the lab, so it is off here.');
    };
  } catch { /* no such channel: nothing to tell */ }
  function setMidi(on, quiet) {
    if (on && !quiet) others?.postMessage('on');
    midiOn = on;
    els.midi.setAttribute('aria-pressed', String(on));
    if (!on) { for (const sound of byMidi.values()) release(sound); byMidi.clear(); bendAt = 0; pressure = 0; untouch(); ranges.fill(-1); rpn.fill(-1); send(); }
    if (midi) listen();
    if (!on) forget();
  }
  // The ports of an earlier answer let go: the next one has its own, and both would play a
  // note twice.
  function forget() {
    if (!midi) return;
    midi.onstatechange = null;
    for (const input of midi.inputs.values()) input.onmidimessage = null;
    midi = null;
  }
  // The Push's scale and key, kept for the next visit.
  if (els.scale && els.root && els.mode) {
    for (const [key, text] of SCALES) els.scale.append(new Option(text, key));
    NAMES.forEach((text, i) => els.root.append(new Option(text, String(i))));
    els.mode.append(new Option('In key', 'key'), new Option('Chromatic', 'chromatic'));
    const set = (name, root, inKey) => {
      const found = SCALES.find(([key]) => key === name) ?? SCALES[0];
      const steps = inKey ? found[2] : CHROMATIC;
      Object.assign(layout, { name: found[0], root: Math.max(0, Math.min(11, root | 0)), inKey, scale: found[2], steps, row: rowOf(steps) });
      els.scale.value = layout.name;
      els.root.value = String(layout.root);
      els.mode.value = inKey ? 'key' : 'chromatic';
    };
    try { const kept = JSON.parse(localStorage.getItem('undead-sid.lab.pads') || '{}'); set(kept.scale, kept.root, kept.inKey !== false); } catch { set('major', 0, true); }
    const changed = () => {
      releasePads();
      set(els.scale.value, Number(els.root.value), els.mode.value === 'key');
      try { localStorage.setItem('undead-sid.lab.pads', JSON.stringify({ scale: layout.name, root: layout.root, inKey: layout.inKey })); } catch {}
      lights();
    };
    for (const select of [els.scale, els.root, els.mode]) select.addEventListener('change', changed);
  }
  // The pads go dark with the page.
  addEventListener('pagehide', () => lights(true));
  if (els.midi && navigator.requestMIDIAccess) {
    els.midi.hidden = false;
    els.midi.addEventListener('click', async () => {
      if (midiOn) return setMidi(false);
      // The click starts the sound: a MIDI note is no gesture the browser counts.
      if (usable()) audio();
      try {
        // Asked again each time it is switched on: a browser that misses a keyboard plugged
        // in later (Firefox on Linux, inferred) finds it then.
        forget();
        midi = await navigator.requestMIDIAccess();
        midi.onstatechange = (event) => {
          // A Push switched off and on is found again as new: its lights start over.
          const port = event?.port;
          if (port && isPush(port) && port.state === 'disconnected' && pushOut) { booting = 0; pushOut = null; }
          listen();
        };
        setMidi(true);
      } catch (err) {
        say('MIDI is not available: ' + (err.message || err.name) + '.');
      }
    });
  }

  function octave(by) {
    base = Math.max(LOWEST_BASE, Math.min(HIGHEST_BASE, base + by));
    releasePads();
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
    // What MIDI came in and what was made of it, as lines of text.
    midiInfo() {
      const lines = [];
      lines.push(!midi ? 'MIDI is off (the MIDI button in the Keyboard card).' : 'Heard: ' + (heardInputs().map((input) => input.name).join(', ') || 'no input') + (deaf.size ? '; muted: ' + deaf.size : '') + (echoes ? '; lights off (echo)' : ''));
      lines.push('MPE: ' + (mpe ? 'yes' : 'not seen (its own message, a Push\'s pad off channel 1, or notes on several channels)'));
      lines.push('Received: ' + (Object.entries(seen.counts).map(([name, count]) => name + ' ' + count).join(', ') || 'nothing yet'));
      if (seen.controllers.size) lines.push('Controllers: ' + [...seen.controllers].sort((a, b) => a - b).join(', ') + '  (1 wheel, 74 slide)');
      for (const [note, it] of touch) lines.push('Note ' + note + (taken.has(note) ? ' (grains)' : ' (keyboard)') + ': channel ' + (it.channel + 1) + ', velocity ' + it.velocity + ', bend ' + (centsOf(note) - note * 100) + ' cents (range ' + range(it.channel) + '), pressure ' + (pressOf(note) < 0 ? 'none' : pressOf(note).toFixed(2)) + ', slide ' + (slides[it.channel] < 0 ? 'none' : slides[it.channel].toFixed(2)));
      if (!touch.size) lines.push('No MIDI note is held.');
      lines.push('', ...seen.last);
      return lines;
    },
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
