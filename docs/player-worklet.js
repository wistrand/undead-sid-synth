// Audio thread: owns the wasm instrument. The main thread sends the compiled module's
// bytes once, then the parameter values and held keys whenever they change. This pulls
// samples in process() and sends some back, with the envelope levels, for the panel's
// monitor. The exports are documented in crates/sid-web/src/lib.rs.
const MONITOR_BLOCK = 1024;

class UndeadSidProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.x = null;        // wasm exports
    this.pending = null;  // the newest state message not yet applied
    this.block = new Float32Array(MONITOR_BLOCK);
    this.fill = 0;
    this.preview = [];    // a tune the panel's PLAY button plays, in blocks from the page
    this.previewAt = 0;   // how far into the first block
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
    } else if (m.type === 'preview') {
      if (m.reset) { this.preview = []; this.previewAt = 0; }
      if (m.samples) this.preview.push(m.samples);
    }
  }

  process(inputs, outputs) {
    const x = this.x;
    if (!x) return true;
    const out = outputs[0];
    const n = out[0].length;
    try {
      const p = this.pending;
      if (p) {
        this.pending = null;
        const count = Math.min(p.values.length, x.ui_value_count());
        new Float64Array(x.memory.buffer, x.synth_values(), count).set(p.values.subarray(0, count));
        if (p.program) { const n = x.program_message_length(); new Uint8Array(x.memory.buffer, x.synth_program(), n).set(p.program.subarray(0, n)); }
        if (p.captures !== undefined) x.synth_captures(p.captures);
        x.synth_apply(p.keys[0], p.keys[1], p.keys[2], p.keys[3]);
      }
      // Samples go out as the chip produced them; the panel's LEVEL knob is the volume.
      const buf = new Float32Array(x.memory.buffer, x.synth_render(n), n);
      const right = new Float32Array(x.memory.buffer, x.synth_right(), n);
      this.mixPreview(buf, right, n);
      out[0].set(buf);
      if (out.length > 1) out[1].set(right);
      // One channel out, and for the monitor: the mean of the two.
      for (let i = 0; i < n; i++) buf[i] = (buf[i] + right[i]) * 0.5;
      if (out.length === 1) out[0].set(buf);
      if (this.fill + n > MONITOR_BLOCK) this.flush();
      if (n <= MONITOR_BLOCK) {
        this.block.set(buf, this.fill);
        this.fill += n;
      }
      if (this.fill === MONITOR_BLOCK) this.flush();
    } catch (err) {
      this.x = null;
      this.port.postMessage({ type: 'stopped', text: String(err && err.message || err) });
    }
    return true;
  }

  // Adds the playing tune's samples that have arrived to both sides.
  mixPreview(left, right, n) {
    let i = 0;
    while (i < n && this.preview.length) {
      const head = this.preview[0];
      const take = Math.min(n - i, head.length - this.previewAt);
      for (let k = 0; k < take; k++) {
        const s = head[this.previewAt + k];
        left[i + k] += s;
        right[i + k] += s;
      }
      i += take;
      this.previewAt += take;
      if (this.previewAt >= head.length) { this.preview.shift(); this.previewAt = 0; }
    }
  }

  flush() {
    const samples = this.block.slice(0, this.fill);
    this.fill = 0;
    const chips = new Uint8Array(this.x.memory.buffer, this.x.synth_chips(), this.x.chip_message_length()).slice();
    this.port.postMessage({ type: 'monitor', samples, chips, envelopes: this.x.synth_envelopes(), notes: [this.x.synth_notes(0), this.x.synth_notes(1), this.x.synth_notes(2)] }, [samples.buffer]);
  }
}

registerProcessor('undead-sid', UndeadSidProcessor);
