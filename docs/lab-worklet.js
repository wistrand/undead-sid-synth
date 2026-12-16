// The lab page's audio thread: plays a recording of register writes from any point. It has
// two chips (crates/sid-lab/src/play.rs): one is heard while the other is brought to where
// playback goes next, for a jump, the start of a loop, other mutes or another model. Then they
// swap, so the sound does not stop.
const CLOCK = 985248;
const REPORT_SAMPLES = 1024;
const PREPARE = 384;                   // samples a preparing chip plays per block, unheard
const WARM_UP = CLOCK / 4;             // how long a chip with no saved state runs before it is heard
const LOOP_AHEAD = CLOCK * 0.4;        // when the loop's start begins to be prepared
const SWAP_AHEAD = CLOCK * 0.12;       // how far ahead a change of chip model is prepared

class LabProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.x = null;
    this.reset();
    this.port.onmessage = (e) => {
      try { this.onMessage(e.data); } catch (err) { this.fail(err); }
    };
  }

  reset() {
    // The tune's recording and the extracted notes': the writes in parts, the cycle they
    // reach to, and the saved states, 6581 and 8580.
    this.takes = [0, 1].map(() => ({ parts: [], end: 0, complete: false, states: [[], []] }));
    this.take = 0;            // the one to play
    this.mutes = [0, 0];      // which voices are muted from a cycle on: [cycle, bits, ...]
    this.mos8580 = 0;
    this.playing = false;
    this.loop = null;         // [from, to] in cycles
    this.heard = null;        // {chip, take, part, at, mos8580, exact}
    this.next = null;         // the same, being prepared, with {to, swapAt}
    this.at = 0;              // where playback is, in cycles
    this.since = 0;
  }

  fail(err) {
    this.x = null;
    this.port.postMessage({ type: 'stopped', text: String(err && err.message || err) });
  }

  onMessage(m) {
    if (m.type === 'wasm') {
      this.x = new WebAssembly.Instance(new WebAssembly.Module(m.bytes), {}).exports;
      this.x.chip_init(sampleRate);
      this.x.lab_input(4096);
      this.settle = Math.ceil(this.x.chip_settle() * CLOCK / sampleRate) + 2;
      this.interval = this.x.state_interval();
      this.port.postMessage({ type: 'ready' });
    } else if (m.type === 'reset') {
      this.reset();
      this.mos8580 = m.mos8580;
    } else if (m.type === 'trace') {
      const take = this.takes[m.take];
      if (m.writes.length) take.parts.push(m.writes);
      take.end = m.end;
      take.complete = m.complete;
    } else if (m.type === 'states') {
      for (let at = 0; at < m.blobs.length; at += m.size) this.takes[m.take].states[m.mos8580].push(m.blobs.subarray(at, at + m.size));
    } else if (m.type === 'loop') {
      this.loop = m.loop;
      if (this.next && this.next.swapAt !== null) this.next = null;
    } else if (m.type === 'play') {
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
      this.mos8580 = m.mos8580;
      this.renew();
    } else if (m.type === 'mutes') {
      this.mutes = m.mutes;
      this.take = m.take;
      this.renew();
    }
  }

  get end() { return this.takes[this.take].end; }

  // Goes on with a chip that has the new model, mutes or recording, where the heard one has come to then.
  renew() {
    if (!this.playing) return;
    if (!this.heard || (this.next && this.next.swapAt === null)) return this.jump(this.next ? this.next.to : this.at);
    const to = this.at + SWAP_AHEAD;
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
    const next = { chip, take, part: 0, at: 0, mos8580: this.mos8580, exact: true, to, swapAt, ready: false, mutes: this.mutes, mute: 0 };
    const muteFrom = (cycle) => {
      while (next.mute + 2 < next.mutes.length && next.mutes[next.mute + 2] <= cycle) next.mute += 2;
      x.chip_mute(chip, cycle, next.mutes[next.mute + 1]);
      next.mute += 2;
    };
    if (index >= 0 && start - index * this.interval <= CLOCK / 2) {
      const state = states[index];
      const at = x.lab_input(state.length);
      new Uint8Array(x.memory.buffer, at, state.length).set(state);
      if (!x.chip_restore(chip, state.length)) throw new Error('a saved state could not be read');
      [next.part, next.at] = this.find(take.parts, index * this.interval);
      muteFrom(index * this.interval);
    } else {
      // No saved state there yet: a chip just switched on, with the registers as they were.
      const from = Math.max(0, Math.floor(start - WARM_UP));
      x.chip_fresh(chip, this.mos8580, from);
      [next.part, next.at] = this.find(take.parts, from);
      muteFrom(from);
      if (from > 0) {
        next.exact = false;
        this.registersBefore(take.parts, next.part, next.at).forEach((value, register) => { if (value >= 0) x.chip_write(chip, from, register, value); });
      }
    }
    this.next = next;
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

  // Plays a chip on, with the writes that fall into it.
  render(voice, count, fade) {
    const x = this.x, parts = voice.take.parts;
    const to = x.chip_cycle(voice.chip) + count * CLOCK / sampleRate + 4;
    for (; voice.mute < voice.mutes.length && voice.mutes[voice.mute] < to; voice.mute += 2) {
      x.chip_mute(voice.chip, voice.mutes[voice.mute], voice.mutes[voice.mute + 1]);
    }
    while (voice.part < parts.length) {
      const writes = parts[voice.part];
      while (voice.at * 2 < writes.length && writes[voice.at * 2] < to) {
        const word = writes[voice.at * 2 + 1];
        x.chip_write(voice.chip, writes[voice.at * 2], word & 255, word >> 8);
        voice.at++;
      }
      if (voice.at * 2 < writes.length) break;
      voice.part++;
      voice.at = 0;
    }
    return x.chip_render(voice.chip, count, fade);
  }

  process(inputs, outputs) {
    if (!this.x) return true;
    try { this.block(outputs[0]); } catch (err) { this.fail(err); }
    return true;
  }

  block(out) {
    const x = this.x, n = out[0].length;
    const add = (voice, fade) => {
      const at = this.render(voice, n, fade);
      const samples = new Float32Array(x.memory.buffer, at, n);
      for (const channel of out) for (let i = 0; i < n; i++) channel[i] += samples[i];
    };
    if (this.leaving) {
      add(this.leaving, -1);
      this.leaving = null;
    }
    if (!this.playing) return;

    const next = this.next;
    if (next && !next.ready) {
      const left = Math.ceil((next.to - x.chip_cycle(next.chip)) * sampleRate / CLOCK);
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
      if (this.at + n * CLOCK / sampleRate + 8 > this.end) {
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
    this.at = x.chip_cycle(this.heard.chip);
    if (this.loop && !this.next && this.at < this.loop[1] && this.at > this.loop[1] - LOOP_AHEAD) this.prepare(this.loop[0], this.loop[1]);
    this.since += n;
    if (this.since >= REPORT_SAMPLES) {
      this.since = 0;
      this.port.postMessage({ type: 'at', cycle: this.at, time: currentTime + n / sampleRate });
    }
  }
}

registerProcessor('sid-lab', LabProcessor);
