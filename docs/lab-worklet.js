// The lab page's audio thread: plays a recording of register writes from any point. It has
// two chips (crates/sid-lab/src/play.rs): one is heard while the other is brought to where
// playback goes next, for a jump, the start of a loop, other mutes or another model. Then they
// swap, so the sound does not stop. A tune for two or three chips has its other chips beside
// each of the two: they start with the registers as they were, without a saved state, play
// the same samples and are summed. Each chip has its own mutes, held registers and
// transpositions; the pitch is one for all.
import { edited } from './lab-edited.js?v=2027.1.1';   // how held registers change a write
let CLOCK = 985248;   // of the machine the recording is of; the page says when it is the NTSC one
const REPORT_SAMPLES = 1024;
const PREPARE = 384;                   // samples a preparing chip plays per block, unheard
const WARM_UP = CLOCK / 4;             // how long a chip with no saved state runs before it is heard
const LOOP_AHEAD = CLOCK * 0.4;        // when the loop's start begins to be prepared
const SWAP_AHEAD = CLOCK * 0.12;       // how far ahead a change of chip model is prepared

const UNCHANGED = { keep: new Uint8Array(25).fill(255), set: new Uint8Array(25), ratio: 1 };

class LabProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.x = null;
    this.edit = UNCHANGED;    // what the page changes in the writes
    this.changes = false;     // whether it changes anything
    this.editChanges = false; // whether the edit alone does
    // A voice's pitch times a ratio from a cycle on, for instruments that are transposed:
    // [cycle, voice 1, voice 2, voice 3, ...], the first at cycle 0.
    this.shifts = [0, 1, 1, 1];
    // The same of every chip of the tune, the first chip's first: 'edit' and 'shifts' are those.
    this.edits = [UNCHANGED, UNCHANGED, UNCHANGED];
    this.shiftsOf = [this.shifts, [0, 1, 1, 1], [0, 1, 1, 1]];
    this.speed = 1;           // the tune's time against the chip's
    this.chips = 1;           // how many chips the tune is written for
    // More instruments as grains by the tune's notes, beside the one the card is of
    // (grains-also): each its own copy of the page's program, which has one engine.
    this.also = new Map();
    this.reset();
    this.port.onmessage = (e) => {
      try { this.onMessage(e.data); } catch (err) { this.fail(err); }
    };
  }

  reset() {
    // The tune's recording and the extracted notes': the writes in parts, the cycle they
    // reach to, and the saved states, 6581 and 8580.
    // 'extra': the writes to a second and third chip, with the chip in the third byte.
    // 'others': the saved states of the second and third chip, where the page has made them.
    this.takes = [0, 1].map(() => this.blank());
    this.mutesOf = [[0, 0], [0, 0], [0, 0]];   // by chip; 'mutes' is the first chip's
    this.take = 0;            // the one to play
    this.mutes = [0, 0];      // which voices are muted from a cycle on: [cycle, bits, ...]
    this.mos8580 = 0;
    this.playing = false;
    this.loop = null;         // [from, to] in cycles
    this.heard = null;        // {chip, take, part, at, mos8580, exact}
    this.next = null;         // the same, being prepared, with {to, swapAt}
    this.at = 0;              // where playback is, in cycles
    this.since = 0;
    this.endGrains();
  }

  // ---- grains (crates/sid-lab/src/grains.rs): in place of the recording's own sound, or
  // beside it where the tune's notes play them (setSong) ----

  // Makes the grains of one chip's writes of the take that plays. It runs the whole recording
  // once, here on the audio thread, where the engine has to live: seconds without sound,
  // which is why the tune is stopped first.
  startGrains(m) {
    const x = this.x, take = this.takes[this.take];
    if (!x.grains_begin) throw new Error('this version of the lab does not support grains');
    // 'keep': the tune plays on, for an instrument's grains that its notes will play.
    if (!m.keep) {
      this.playing = false;
      this.next = null;
      this.leaving = null;
      this.heard = null;
    }
    this.endGrains();
    const chip = m.chip || 0, began = Date.now();
    // An instrument's one note, where the page sends it; else the tune:
    // the first chip's writes as they are; another chip's picked out of the others', without the chip's number.
    const parts = m.writes ? [m.writes] : chip === 0 ? take.parts : take.extra.map((writes) => {
      const own = new Uint32Array(writes.length);
      let count = 0;
      for (let i = 0; i < writes.length; i += 2) if ((writes[i + 1] >> 16 & 3) === chip) { own[count++] = writes[i]; own[count++] = writes[i + 1] & 0xFFFF; }
      return own.subarray(0, count);
    });
    const words = parts.reduce((sum, writes) => sum + writes.length, 0);
    const at = x.lab_input(words * 4);
    if (!at) throw new Error('the recording has too many writes for grains');
    let to = at;
    for (const writes of parts) {
      new Uint8Array(x.memory.buffer, to, writes.byteLength).set(new Uint8Array(writes.buffer, writes.byteOffset, writes.byteLength));
      to += writes.byteLength;
    }
    x.grains_begin(words / 2, m.writes ? m.end : take.end, this.mos8580, sampleRate);
    // 'root': the note an instrument's recording is of; keys then play intervals from it.
    // 'song': an instrument's notes in the tune, which then plays on beside the grains
    // (setSong); 'active' the ones that sound, 'pos' where the tune was at the last look.
    this.grains = { since: 0, frozen: true, run: m.run, root: m.writes && m.root !== null && m.root !== undefined ? m.root : -1, song: null, active: new Map(), index: 0, pos: -1 };
    this.setGrains(m.settings);
    x.grains_gated(m.gated ? 1 : 0);
    x.grains_seek(m.at);
    this.port.postMessage({ type: 'grains', on: true, run: m.run, ms: Date.now() - began });
  }

  setGrains(s) {
    this.grains.frozen = s.frozen;
    this.setGrainsOf(this.x, s);
  }

  setGrainsOf(x, s) {
    // The stretch and the shared filter first: grains_set keeps them.
    if (x.grains_bounds) x.grains_bounds(s.from ?? -1, s.to ?? -1);
    if (x.grains_bus) x.grains_bus(s.filter !== 'own' ? 1 : 0, s.filter === 'tune' ? 1 : 0, s.filterCutoff, s.resonance, s.kind);
    x.grains_set(s.frozen ? 1 : 0, s.scan, s.length, s.density, s.scatter, s.pitch, s.detune, s.cutoff, s.jitter, s.level, s.attack ?? 0.5);
  }

  // One more instrument as grains by the tune's notes: its note's writes, its settings and
  // its notes, in an engine of its own. Made here on the audio thread, as the first is.
  alsoGrains(m) {
    if (!this.grains) return;
    this.also.delete(m.id);
    if (!m.on) return;
    const x = new WebAssembly.Instance(this.module, {}).exports;
    x.chip_init(sampleRate);
    x.lab_input(4096);
    x.lab_clock(CLOCK);
    const at = x.lab_input(m.writes.byteLength);
    if (!at) throw new Error('the instrument has too many writes for grains');
    new Uint8Array(x.memory.buffer, at, m.writes.byteLength).set(new Uint8Array(m.writes.buffer, m.writes.byteOffset, m.writes.byteLength));
    x.grains_begin(m.writes.length / 2, m.end, this.mos8580, sampleRate);
    this.setGrainsOf(x, m.settings);
    x.grains_gated(1);
    x.grains_seek(m.at);
    this.also.set(m.id, { x, root: m.root !== null && m.root !== undefined ? m.root : -1, song: m.notes, active: new Map(), index: 0, pos: -1 });
    this.port.postMessage({ type: 'grains-also', id: m.id, run: this.grains.run });
  }

  // The notes the tune has for the instrument the grains are of: [start, end, cents, id]
  // each, in cycles of the tune, by start. With them the tune plays on and starts the
  // grains note by note, where without them the grains are in its place. Null: none.
  setSong(notes) {
    const g = this.grains;
    this.songOff(g, this.x);
    g.song = notes && notes.length ? notes : null;
    g.pos = -1;
  }

  songOff(g, x) {
    for (const id of g.active.keys()) x.grains_note(id, 0, -1, 0, 0);
    g.active.clear();
  }

  // Starts and ends the song's notes up to where the tune is. Once a block: a note is at
  // most a block late, 3 ms.
  songNotes(g, x) {
    const notes = g.song;
    if (!this.playing || !this.heard) {
      if (g.active.size) this.songOff(g, x);
      g.pos = -1;
      return;
    }
    const at = this.at;
    if (g.pos < 0 || at < g.pos || at - g.pos > CLOCK * 0.3 * Math.max(1, this.speed)) {
      // A start, a jump or a loop's turn: from the notes that sound there.
      this.songOff(g, x);
      let low = 0, high = notes.length / 4;
      while (low < high) { const middle = (low + high) >> 1; if (notes[middle * 4] < at) low = middle + 1; else high = middle; }
      g.index = low;
      for (let i = Math.max(0, low - 64); i < low; i++) {
        if (notes[i * 4 + 1] > at) { x.grains_note(notes[i * 4 + 3], notes[i * 4 + 2], g.root, 1, 1); g.active.set(notes[i * 4 + 3], notes[i * 4 + 1]); }
      }
    }
    for (; g.index * 4 < notes.length && notes[g.index * 4] <= at; g.index++) {
      const i = g.index * 4;
      if (notes[i + 1] <= at) continue;
      x.grains_note(notes[i + 3], notes[i + 2], g.root, 1, 1);
      g.active.set(notes[i + 3], notes[i + 1]);
    }
    for (const [id, end] of g.active) if (end <= at) { x.grains_note(id, 0, -1, 0, 0); g.active.delete(id); }
    g.pos = at;
  }

  endGrains() {
    if (!this.grains) return;
    const run = this.grains.run;
    this.grains = null;
    this.also.clear();
    if (this.x) this.x.grains_end();
    this.port.postMessage({ type: 'grains', on: false, run });
  }

  blank() { return { parts: [], extra: [], end: 0, complete: false, states: [[], []], others: [[[], []], [[], []]] }; }

  fail(err) {
    this.x = null;
    this.port.postMessage({ type: 'stopped', text: String(err && err.message || err) });
  }

  onMessage(m) {
    if (m.type === 'wasm') {
      this.module = new WebAssembly.Module(m.bytes);
      this.x = new WebAssembly.Instance(this.module, {}).exports;
      this.x.chip_init(sampleRate);
      this.x.lab_input(4096);
      this.settle = Math.ceil(this.x.chip_settle() * CLOCK / sampleRate) + 2;
      this.interval = this.x.state_interval();
      this.port.postMessage({ type: 'ready' });
    } else if (m.type === 'tracks') {
      // A song's tracks that the whole synth plays, rendered by the page: left and right
      // in turn at their own rate, mixed in by the tune's time. Null: the tune has none.
      this.tracks = m.samples ? { samples: m.samples, rate: m.rate } : null;
    } else if (m.type === 'clock') {
      // Between tunes, after a reset: the chips begin anew.
      CLOCK = m.clock;
      this.chips = Math.max(1, Math.min(3, m.chips || 1));
      this.x.lab_clock(m.clock);
      this.settle = Math.ceil(this.x.chip_settle() * CLOCK / sampleRate) + 2;
    } else if (m.type === 'grains') {
      if (m.on) this.startGrains(m); else this.endGrains();
    } else if (m.type === 'grains-set') {
      if (this.grains) this.setGrains(m.settings);
    } else if (m.type === 'grains-also') {
      this.alsoGrains(m);
    } else if (m.type === 'grains-also-set') {
      const g = this.also.get(m.id);
      if (g) { this.setGrainsOf(g.x, m.settings); g.x.grains_seek(m.at); }
    } else if (m.type === 'grains-song') {
      if (this.grains) this.setSong(m.notes);
    } else if (m.type === 'grains-gated') {
      if (this.grains) this.x.grains_gated(m.on ? 1 : 0);
    } else if (m.type === 'grains-note') {
      // note -1: every note let go.
      if (this.grains) { if (m.note < 0) for (let note = 0; note < 128; note++) this.x.grains_note(note, 0, -1, 0, 0); else this.x.grains_note(m.note, m.cents ?? m.note * 100, this.grains.root, m.level ?? 1, m.on ? 1 : 0); }
    } else if (m.type === 'grains-place') {
      if (this.grains && this.x.grains_note_position) this.x.grains_note_position(m.note, m.cycles);
    } else if (m.type === 'grains-seek') {
      if (this.grains) this.x.grains_seek(m.at);
    } else if (m.type === 'reset') {
      this.reset();
      this.mos8580 = m.mos8580;
    } else if (m.type === 'trace') {
      const take = this.takes[m.take];
      if (m.writes.length) take.parts.push(m.writes);
      if (m.extra && m.extra.length) take.extra.push(m.extra);
      take.end = m.end;
      take.complete = m.complete;
      if (m.renew && m.take === this.take) this.renew();
    } else if (m.type === 'retake') {
      if (m.take === this.take) this.endGrains();
      // Made again (the lab's edited instruments): the chips that play it start over there.
      this.takes[m.take] = this.blank();
    } else if (m.type === 'states') {
      const list = m.other === undefined ? this.takes[m.take].states[m.mos8580] : this.takes[m.take].others[m.other][m.mos8580];
      for (let at = 0; at < m.blobs.length; at += m.size) list.push(m.blobs.subarray(at, at + m.size));
    } else if (m.type === 'loop') {
      this.loop = m.loop;
      if (this.next && this.next.swapAt !== null) this.next = null;
    } else if (m.type === 'play') {
      // Grains that the tune's notes play stay: the tune plays beside them.
      if (!this.grains || !this.grains.song) this.endGrains();
      this.playing = true;
      this.jump(m.at);
    } else if (m.type === 'jump') {
      this.at = m.at;
      if (this.playing) this.jump(m.at);
    } else if (m.type === 'pause') {
      this.playing = false;
      this.next = null;
      this.leaving = this.heard;
      this.heard = null;
    } else if (m.type === 'model') {
      this.endGrains();
      this.mos8580 = m.mos8580;
      this.renew();
    } else if (m.type === 'mutes') {
      this.mutesOf[m.chip || 0] = m.mutes;
      this.mutes = this.mutesOf[0];
      if (m.take !== this.take) this.endGrains();
      this.take = m.take;
      this.renew();
    } else if (m.type === 'edits') {
      // At once, on the chips that play: a register whose value comes out differently is
      // written again, as the tune could have done.
      const before = this.edit, others = this.edits;
      this.edits = m.edits;
      this.edit = m.edits[0];
      m.edit = this.edit;
      this.editChanges = m.edit.ratio !== 1 || m.edit.keep.some((bits) => bits !== 255) || m.edit.set.some((bits) => bits !== 0);
      this.changes = this.editChanges || this.shifts.length > 4;
      for (const voice of [this.heard, this.next]) {
        if (!voice || !this.x) continue;
        voice.shadow ??= this.registersBefore(voice.take.parts, voice.part, voice.at);
        const cycle = this.x.chip_cycle(voice.chip);
        for (let r = 0; r < 25; r++) {
          const now = edited(voice.shadow, r, this.edit, voice.by);
          if (now !== edited(voice.shadow, r, before, voice.by)) this.x.chip_write(voice.chip, cycle, r, now);
        }
        for (const other of voice.others || []) {
          for (let r = 0; r < 25; r++) {
            const now = edited(other.shadow, r, this.edits[other.of], other.by);
            if (now !== edited(other.shadow, r, others[other.of], other.by)) this.x.chip_write(other.chip, cycle, r, now);
          }
        }
      }
    } else if (m.type === 'shifts') {
      // As with mutes: a chip is prepared with them and takes over.
      this.shiftsOf[m.chip || 0] = m.shifts;
      this.shifts = this.shiftsOf[0];
      this.changes = this.editChanges || this.shifts.length > 4;
      this.renew();
    } else if (m.type === 'speed') {
      // From where each chip is now.
      for (const voice of [this.heard, this.next]) {
        if (!voice || !this.x) continue;
        [voice.tBase, voice.cBase] = [this.tune(voice), this.x.chip_cycle(voice.chip)];
        voice.speed = m.speed;
      }
      this.speed = m.speed;
    }
  }

  get end() { return this.takes[this.take].end; }

  // A chip counts its own cycles; the tune's are 'speed' times as many from where the chip
  // was set up or the speed last changed.
  tune(voice) { return voice.tBase + (this.x.chip_cycle(voice.chip) - voice.cBase) * voice.speed; }
  chipAt(voice, cycle) { return Math.floor(voice.cBase + (cycle - voice.tBase) / voice.speed); }

  // A write of the tune's, as the page has changed it. A frequency has two registers and
  // is changed as one number, so both are written.
  write(voice, cycle, register, value) {
    const x = this.x;
    // A chip keeps the transpositions it was set up with until the next one takes over.
    const changes = this.editChanges || voice.shifts.length > 4;
    if (register >= 25 || (!changes && !voice.shadow)) return x.chip_write(voice.chip, cycle, register, value);
    voice.shadow ??= this.registersBefore(voice.take.parts, voice.part, voice.at);
    voice.shadow[register] = value;
    if (!changes) return x.chip_write(voice.chip, cycle, register, value);
    if (register < 21 && register % 7 < 2) {
      const low = register - register % 7;
      x.chip_write(voice.chip, cycle, low, edited(voice.shadow, low, this.edit, voice.by));
      x.chip_write(voice.chip, cycle, low + 1, edited(voice.shadow, low + 1, this.edit, voice.by));
    } else x.chip_write(voice.chip, cycle, register, edited(voice.shadow, register, this.edit, voice.by));
  }

  // A tune's second (k 0) or third chip beside one of the two that play.
  other(voice, k) { return 2 + voice.chip * 2 + k; }

  // Takes a chip's voices to the transpositions in effect at a cycle of the tune. A voice
  // whose ratio changes gets its frequency written again there, as its instrument has it.
  shiftTo(voice, cycle) {
    const shifts = voice.shifts;
    while (voice.shift + 4 < shifts.length && shifts[voice.shift + 4] <= cycle) {
      voice.shift += 4;
      for (let v = 0; v < 3; v++) {
        const ratio = shifts[voice.shift + 1 + v];
        if (ratio === voice.by[v]) continue;
        voice.by[v] = ratio;
        voice.shadow ??= this.registersBefore(voice.take.parts, voice.part, voice.at);
        const at = this.chipAt(voice, shifts[voice.shift]);
        this.x.chip_write(voice.chip, at, v * 7, edited(voice.shadow, v * 7, this.edit, voice.by));
        this.x.chip_write(voice.chip, at, v * 7 + 1, edited(voice.shadow, v * 7 + 1, this.edit, voice.by));
      }
    }
  }

  // Goes on with a chip that has the new model, mutes or recording, where the heard one has come to then.
  renew() {
    if (!this.playing) return;
    if (!this.heard || (this.next && this.next.swapAt === null)) return this.jump(this.next ? this.next.to : this.at);
    const to = this.at + SWAP_AHEAD * this.speed;
    if (this.loop && this.at < this.loop[1] && to >= this.loop[1]) this.prepare(this.loop[0], this.loop[1]);
    else this.prepare(to < this.end ? to : this.at, to < this.end ? to : null);
  }

  jump(to) { this.prepare(Math.max(0, Math.min(to, this.end)), null); }

  // The first write at or after a cycle.
  find(parts, cycle) {
    let part = 0;
    while (part < parts.length && parts[part][parts[part].length - 2] < cycle) part++;
    let at = 0;
    if (part < parts.length) {
      const writes = parts[part];
      let high = writes.length / 2;
      while (at < high) {
        const middle = (at + high) >> 1;
        if (writes[middle * 2] < cycle) at = middle + 1; else high = middle;
      }
    }
    return [part, at];
  }

  // Sets the chip that is not heard to a little before a cycle; process() plays it up to
  // there. 'swapAt' is the cycle the other one reaches when they swap, null for at once.
  prepare(to, swapAt) {
    const x = this.x, chip = this.heard && this.heard.chip === 0 ? 1 : 0;
    if (this.leaving && this.leaving.chip === chip) this.leaving = null;
    const take = this.takes[this.take], states = take.states[this.mos8580];
    const start = Math.max(0, to - this.settle);
    const index = Math.min(Math.floor(start / this.interval), states.length - 1);
    const next = { chip, take, part: 0, at: 0, mos8580: this.mos8580, exact: true, to, swapAt, ready: false, mutes: this.mutes, mute: 0, shadow: null, tBase: 0, cBase: 0, speed: this.speed, shifts: this.shifts, shift: 0, by: [1, 1, 1] };
    const muteFrom = (cycle) => {
      while (next.mute + 2 < next.mutes.length && next.mutes[next.mute + 2] <= cycle) next.mute += 2;
      x.chip_mute(chip, cycle, next.mutes[next.mute + 1]);
      next.mute += 2;
    };
    const saved = index >= 0 && start - index * this.interval <= CLOCK / 2;
    if (saved) {
      const state = states[index];
      const at = x.lab_input(state.length);
      new Uint8Array(x.memory.buffer, at, state.length).set(state);
      if (!x.chip_restore(chip, state.length)) throw new Error('a saved state could not be read');
      [next.part, next.at] = this.find(take.parts, index * this.interval);
      next.tBase = next.cBase = index * this.interval;
      muteFrom(index * this.interval);
    } else {
      // No saved state there yet: a chip just switched on, with the registers as they were.
      const from = Math.max(0, Math.floor(start - WARM_UP));
      x.chip_fresh(chip, this.mos8580, from);
      [next.part, next.at] = this.find(take.parts, from);
      next.tBase = next.cBase = from;
      muteFrom(from);
      if (from > 0) {
        next.exact = false;
        this.registersBefore(take.parts, next.part, next.at).forEach((value, register) => { if (value >= 0) x.chip_write(chip, from, register, value); });
      }
    }
    // A saved state is the tune's own: what the page changes is written over it. The chip
    // then plays a little before it is heard, but an envelope can be off until its next note.
    while (next.shift + 4 < next.shifts.length && next.shifts[next.shift + 4] <= next.tBase) next.shift += 4;
    next.by = [1, 2, 3].map((k) => next.shifts[next.shift + k]);
    if (this.changes) {
      next.shadow = this.registersBefore(take.parts, next.part, next.at);
      for (let r = 0; r < 25; r++) {
        const value = edited(next.shadow, r, this.edit, next.by);
        if (value !== Math.max(0, next.shadow[r])) x.chip_write(chip, next.cBase, r, value);
      }
    }
    // The tune's other chips: switched on where this one starts, with the registers as
    // they were. They have no saved states, so their envelopes can be off until the next note.
    if (this.chips > 1) {
      const from = next.cBase;
      [next.xPart, next.xAt] = this.find(take.extra, from);
      next.others = this.othersBefore(take.extra, next.xPart, next.xAt).slice(0, this.chips - 1).map((shadow, k) => {
        const other = { chip: this.other(next, k), of: k + 1, shadow, mutes: this.mutesOf[k + 1], mute: 0, shifts: this.shiftsOf[k + 1], shift: 0, by: [1, 1, 1] };
        // Its saved state where the page has made it (when the chip was shown), or else a
        // chip just switched on: then its envelopes can be off until the next note.
        const state = saved ? take.others[k][this.mos8580][index] : null;
        if (state) {
          const at = x.lab_input(state.length);
          new Uint8Array(x.memory.buffer, at, state.length).set(state);
          if (!x.chip_restore(other.chip, state.length)) throw new Error('a saved state could not be read');
        } else x.chip_fresh(other.chip, this.mos8580, from);
        while (other.mute + 2 < other.mutes.length && other.mutes[other.mute + 2] <= next.tBase) other.mute += 2;
        x.chip_mute(other.chip, from, other.mutes[other.mute + 1]);
        other.mute += 2;
        while (other.shift + 4 < other.shifts.length && other.shifts[other.shift + 4] <= next.tBase) other.shift += 4;
        other.by = [1, 2, 3].map((n) => other.shifts[other.shift + n]);
        for (let r = 0; r < 25; r++) {
          const value = edited(shadow, r, this.edits[other.of], other.by);
          if (state ? value !== Math.max(0, shadow[r]) : shadow[r] >= 0 || value !== 0) x.chip_write(other.chip, from, r, value);
        }
        return other;
      });
    }
    this.next = next;
  }

  // The registers of the second and third chip before a write of theirs.
  othersBefore(parts, part, at) {
    const held = [new Int16Array(25).fill(-1), new Int16Array(25).fill(-1)];
    for (let p = Math.min(part, parts.length - 1); p >= 0; p--) {
      const writes = parts[p];
      for (let i = p === part ? at - 1 : writes.length / 2 - 1; i >= 0; i--) {
        const word = writes[i * 2 + 1], register = word & 255, k = (word >> 16 & 3) - 1;
        if (k >= 0 && k < 2 && register < 25 && held[k][register] < 0) held[k][register] = word >> 8 & 255;
      }
    }
    return held;
  }

  // As shiftTo, for one of the other chips.
  shiftOther(voice, other, cycle) {
    const shifts = other.shifts;
    while (other.shift + 4 < shifts.length && shifts[other.shift + 4] <= cycle) {
      other.shift += 4;
      for (let v = 0; v < 3; v++) {
        const ratio = shifts[other.shift + 1 + v];
        if (ratio === other.by[v]) continue;
        other.by[v] = ratio;
        const at = this.chipAt(voice, shifts[other.shift]);
        this.x.chip_write(other.chip, at, v * 7, edited(other.shadow, v * 7, this.edits[other.of], other.by));
        this.x.chip_write(other.chip, at, v * 7 + 1, edited(other.shadow, v * 7 + 1, this.edits[other.of], other.by));
      }
    }
  }

  // The other chips' mutes and writes up to a cycle of the tune.
  writeOthers(voice, to) {
    const x = this.x, parts = voice.take.extra;
    for (const other of voice.others) {
      for (; other.mute < other.mutes.length && other.mutes[other.mute] < to; other.mute += 2) {
        x.chip_mute(other.chip, this.chipAt(voice, other.mutes[other.mute]), other.mutes[other.mute + 1]);
      }
    }
    while (voice.xPart < parts.length) {
      const writes = parts[voice.xPart];
      for (; voice.xAt * 2 < writes.length && writes[voice.xAt * 2] < to; voice.xAt++) {
        const word = writes[voice.xAt * 2 + 1], register = word & 255, k = (word >> 16 & 3) - 1;
        const other = voice.others[k];
        if (!other) continue;
        const { chip, shadow } = other, edit = this.edits[other.of], cycle = this.chipAt(voice, writes[voice.xAt * 2]);
        this.shiftOther(voice, other, writes[voice.xAt * 2]);
        if (register >= 25) { x.chip_write(chip, cycle, register, word >> 8 & 255); continue; }
        shadow[register] = word >> 8 & 255;
        if (register < 21 && register % 7 < 2) {
          const low = register - register % 7;
          x.chip_write(chip, cycle, low, edited(shadow, low, edit, other.by));
          x.chip_write(chip, cycle, low + 1, edited(shadow, low + 1, edit, other.by));
        } else x.chip_write(chip, cycle, register, edited(shadow, register, edit, other.by));
      }
      if (voice.xAt * 2 < writes.length) break;
      voice.xPart++;
      voice.xAt = 0;
    }
  }

  registersBefore(parts, part, at) {
    const registers = new Int16Array(25).fill(-1);
    let left = 25;
    for (let p = Math.min(part, parts.length - 1); p >= 0 && left; p--) {
      const writes = parts[p];
      for (let i = p === part ? at - 1 : writes.length / 2 - 1; i >= 0 && left; i--) {
        const word = writes[i * 2 + 1], register = word & 255;
        if (register < 25 && registers[register] < 0) { registers[register] = word >> 8; left--; }
      }
    }
    return registers;
  }

  // Plays a chip on, with the writes that fall into it, and the tune's other chips beside
  // it. Returns where each one's samples are.
  render(voice, count, fade) {
    const x = this.x, parts = voice.take.parts;
    const to = voice.tBase + (x.chip_cycle(voice.chip) + count * CLOCK / sampleRate + 4 - voice.cBase) * voice.speed;
    for (; voice.mute < voice.mutes.length && voice.mutes[voice.mute] < to; voice.mute += 2) {
      x.chip_mute(voice.chip, this.chipAt(voice, voice.mutes[voice.mute]), voice.mutes[voice.mute + 1]);
    }
    while (voice.part < parts.length) {
      const writes = parts[voice.part];
      while (voice.at * 2 < writes.length && writes[voice.at * 2] < to) {
        const word = writes[voice.at * 2 + 1];
        this.shiftTo(voice, writes[voice.at * 2]);
        voice.at++;
        this.write(voice, this.chipAt(voice, writes[voice.at * 2 - 2]), word & 255, word >> 8);
      }
      if (voice.at * 2 < writes.length) break;
      voice.part++;
      voice.at = 0;
    }
    this.shiftTo(voice, Math.ceil(to) - 1);
    if (!voice.others) return [x.chip_render(voice.chip, count, fade)];
    this.writeOthers(voice, to);
    for (const other of voice.others) this.shiftOther(voice, other, Math.ceil(to) - 1);
    return [x.chip_render(voice.chip, count, fade), ...voice.others.map((other) => x.chip_render(other.chip, count, fade))];
  }

  process(inputs, outputs) {
    if (!this.x) return true;
    try { this.block(outputs[0]); } catch (err) { this.fail(err); }
    return true;
  }

  block(out) {
    const x = this.x, n = out[0].length;
    // Scaled as the tune's own player scales the sum of its chips; one chip is not scaled.
    const gain = x.chip_gain(this.chips);
    const add = (voice, fade) => {
      for (const at of this.render(voice, n, fade)) {
        const samples = new Float32Array(x.memory.buffer, at, n);
        for (const channel of out) for (let i = 0; i < n; i++) channel[i] += samples[i] * gain;
      }
    };
    if (this.leaving) {
      add(this.leaving, -1);
      this.leaving = null;
    }
    if (this.grains) {
      const song = Boolean(this.grains.song);
      if (song) this.songNotes(this.grains, x);
      const left = x.grains_render(n), right = x.grains_right();
      if (song) {
        // Beside the tune, which is added below.
        const l = new Float32Array(x.memory.buffer, left, n), r = new Float32Array(x.memory.buffer, right, n);
        for (let i = 0; i < n; i++) { out[0][i] += l[i]; if (out[1]) out[1][i] += r[i]; }
        for (const g of this.also.values()) {
          this.songNotes(g, g.x);
          const l = new Float32Array(g.x.memory.buffer, g.x.grains_render(n), n), r = new Float32Array(g.x.memory.buffer, g.x.grains_right(), n);
          for (let i = 0; i < n; i++) { out[0][i] += l[i]; if (out[1]) out[1][i] += r[i]; }
        }
      } else {
        out[0].set(new Float32Array(x.memory.buffer, left, n));
        if (out[1]) out[1].set(new Float32Array(x.memory.buffer, right, n));
      }
      this.grains.since += n;
      // Some thirty times a second, for the card's picture: the page runs it on by the clock between two.
      if (this.grains.since >= 1536) {
        this.grains.since = 0;
        const sounding = x.grains_view();
        const views = new Uint32Array(x.memory.buffer, x.grains_views(), sounding * 4).slice();
        this.port.postMessage({ type: 'grains-at', cycle: x.grains_cursor(), sounding, views, dropped: x.grains_dropped(), rate: sampleRate }, [views.buffer]);
      }
      if (!song) return;
    }
    if (!this.playing) return;

    const next = this.next;
    if (next && !next.ready) {
      const left = Math.ceil((next.to - this.tune(next)) / next.speed * sampleRate / CLOCK);
      if (left > 0) this.render(next, Math.min(left, PREPARE), 0);
      next.ready = left <= PREPARE;
    }
    if (this.next && this.next.ready && (!this.heard || this.next.swapAt === null || this.at >= this.next.swapAt)) {
      if (this.heard) add(this.heard, -1);
      this.heard = this.next;
      this.next = null;
      add(this.heard, 1);
      this.port.postMessage({ type: 'started', exact: this.heard.exact });
    } else if (this.heard) {
      // Not past what is recorded: wait for more of it, or end.
      if (this.at + n * CLOCK / sampleRate * this.speed + 8 > this.end) {
        if (this.takes[this.take].complete) {
          this.playing = false;
          this.leaving = this.heard;
          this.heard = null;
          this.next = null;
          this.at = this.end;
          this.port.postMessage({ type: 'ended' });
        }
        return;
      }
      add(this.heard, 0);
    } else {
      return;
    }
    this.at = this.tune(this.heard);
    if (this.tracks) {
      // The synth's tracks over the stretch of the tune that was just played, at its
      // speed: counted back from where the tune is, so that a jump is no stretch.
      const { samples, rate } = this.tracks, step = CLOCK / sampleRate * this.speed, frames = samples.length >> 1;
      const start = this.at - step * n;
      for (let i = 0; i < n; i++) {
        const at = Math.floor((start + step * i) * rate / CLOCK);
        if (at < 0) continue;
        if (at >= frames) break;
        out[0][i] += samples[at * 2] / 32768;
        if (out[1]) out[1][i] += samples[at * 2 + 1] / 32768;
      }
    }
    if (this.loop && !this.next && this.at < this.loop[1] && this.at > this.loop[1] - LOOP_AHEAD * this.speed) this.prepare(this.loop[0], this.loop[1]);
    this.since += n;
    if (this.since >= REPORT_SAMPLES) {
      this.since = 0;
      this.port.postMessage({ type: 'at', cycle: this.at, time: currentTime + n / sampleRate });
    }
  }
}

registerProcessor('sid-lab', LabProcessor);
