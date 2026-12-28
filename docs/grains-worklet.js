// Audio thread of grains.html: the wasm instrument of the panel page (the synth_* exports,
// crates/sid-web/src/lib.rs) without the panel, and a melody played on the sample. The main
// thread sends the module's bytes once, the parameter values when they change, and the
// melody as key changes at sample counts. This sends back what the grains are doing.
const VIEW_BLOCK = 1024;
const GRAIN_BYTES = 25 * 8; // the end of the chip message: grains::Source::view

class GrainsPageProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.x = null;
    this.pending = null;      // the newest values not yet applied
    this.keys = new Uint32Array(4);   // the melody's
    this.own = new Uint32Array(4);    // keys clicked on the page
    this.dirty = false;
    this.events = [];         // {at, note, on}, in order
    this.length = 0;          // the melody's, in samples
    this.next = 0;
    this.pos = 0;
    this.playing = false;
    this.since = 0;
    this.peak = 0;
    this.port.onmessage = (e) => this.onMessage(e.data);
  }

  onMessage(m) {
    if (m.type === 'wasm') {
      try {
        const x = new WebAssembly.Instance(new WebAssembly.Module(m.bytes), {}).exports;
        x.synth_init(sampleRate);
        this.x = x;
        this.port.postMessage({ type: 'ready', rate: sampleRate });
      } catch (err) {
        this.port.postMessage({ type: 'stopped', text: String(err && err.message || err) });
      }
    } else if (m.type === 'state') {
      this.pending = m;
    } else if (m.type === 'melody') {
      this.events = m.events;
      this.length = m.length;
      this.rewind();
    } else if (m.type === 'play') {
      this.rewind();
      this.playing = m.on;
    } else if (m.type === 'key') {
      const bit = 1 << (m.note & 31);
      if (m.on) this.own[m.note >> 5] |= bit; else this.own[m.note >> 5] &= ~bit;
      this.dirty = true;
    }
  }

  rewind() {
    this.pos = 0;
    this.next = 0;
    this.keys.fill(0);
    this.dirty = true;
  }

  // The melody's key changes that are due, and how many samples there are to the next.
  step() {
    if (!this.playing || !this.length) return Infinity;
    if (this.pos >= this.length) { this.pos = 0; this.next = 0; this.keys.fill(0); this.dirty = true; }
    while (this.next < this.events.length && this.events[this.next].at <= this.pos) {
      const e = this.events[this.next++];
      const bit = 1 << (e.note & 31);
      if (e.on) this.keys[e.note >> 5] |= bit; else this.keys[e.note >> 5] &= ~bit;
      this.dirty = true;
    }
    const to = this.next < this.events.length ? this.events[this.next].at : this.length;
    return Math.max(1, Math.min(to, this.length) - this.pos);
  }

  process(inputs, outputs) {
    const x = this.x;
    if (!x) return true;
    const out = outputs[0];
    const n = out[0].length;
    try {
      let done = 0;
      while (done < n) {
        const take = Math.min(n - done, this.step());
        const p = this.pending;
        if (p || this.dirty) {
          if (p) {
            this.pending = null;
            const count = Math.min(p.values.length, x.ui_value_count());
            new Float64Array(x.memory.buffer, x.synth_values(), count).set(p.values.subarray(0, count));
            x.synth_captures(p.captures);
          }
          this.dirty = false;
          const k = this.keys, o = this.own;
          x.synth_apply(k[0] | o[0], k[1] | o[1], k[2] | o[2], k[3] | o[3]);
        }
        const left = new Float32Array(x.memory.buffer, x.synth_render(take), take);
        const right = new Float32Array(x.memory.buffer, x.synth_right(), take);
        out[0].set(left, done);
        if (out.length > 1) out[1].set(right, done);
        else for (let i = 0; i < take; i++) out[0][done + i] = (left[i] + right[i]) * 0.5;
        for (let i = 0; i < take; i++) { const a = Math.abs(left[i]); if (a > this.peak) this.peak = a; }
        done += take;
        if (this.playing) this.pos += take;
      }
      this.since += n;
      if (this.since >= VIEW_BLOCK) {
        this.since = 0;
        const length = x.chip_message_length();
        const grains = new Uint8Array(x.memory.buffer, x.synth_chips() + length - GRAIN_BYTES, GRAIN_BYTES).slice();
        this.port.postMessage({ type: 'view', grains, pos: this.pos, playing: this.playing, peak: this.peak }, [grains.buffer]);
        this.peak = 0;
      }
    } catch (err) {
      this.x = null;
      this.port.postMessage({ type: 'stopped', text: String(err && err.message || err) });
    }
    return true;
  }
}

registerProcessor('undead-grains', GrainsPageProcessor);
