// The lab page's background work, one job per worker: 'trace' records the tune's register
// writes, 'notes' runs the analyzer, 'states' saves the chip's state along the recording,
// 'scope' runs the chip for the waveforms: crates/sid-lab/src/lib.rs. 'export' packs the tune for a DAW with the panel's own wasm
// (export_* in crates/sid-web/src/lib.rs), so both pages make the same archive.
let x = null;

// The call may grow the memory, which replaces its buffer: so it comes first.
// lab_input gives no place for more than it takes (INPUT_MAX in crates/sid-lab/src/lib.rs).
const put = (bytes) => {
  const at = x.lab_input(bytes.length);
  if (!at) throw new Error('it is ' + (bytes.length / 1048576).toFixed(0) + ' MB, more than the page takes in one piece');
  new Uint8Array(x.memory.buffer, at, bytes.length).set(bytes);
};
const text = () => new TextDecoder().decode(new Uint8Array(x.memory.buffer, x.lab_text(), x.lab_text_length()).slice());
const words = (at, length) => new Uint32Array(x.memory.buffer, at, length).slice();
const bytes = (at, length) => new Uint8Array(x.memory.buffer, at, length).slice();

function trace(m) {
  put(m.tune);
  if (!x.trace_begin(m.tune.length, m.song, m.seconds)) throw new Error(text());
  postMessage({ type: 'about', about: JSON.parse(text()) });
  let progress = 0;
  while (progress < 1) {
    progress = x.trace_step(100);
    const writes = words(x.trace_writes(), x.trace_writes_length());
    const frames = words(x.trace_frames(), x.trace_frames_length());
    // The writes to a tune's second and third chip, apart from the first chip's.
    const extra = words(x.trace_extra(), x.trace_extra_length());
    postMessage({ type: 'trace', writes, frames, extra, end: x.trace_end(), progress, stopped: progress < 1 ? '' : text() }, [writes.buffer, frames.buffer, extra.buffer]);
  }
  // What the whole recording says about the tune.
  if (x.trace_findings && x.trace_findings()) postMessage({ type: 'findings', found: JSON.parse(text()) });
}

function notes(m) {
  // A song in the .sidsong format has its notes and instruments in it: nothing is searched for.
  if (m.sidsong) {
    put(m.sidsong);
    if (!x.notes_song || !x.notes_song(m.sidsong.length)) throw new Error(x.notes_song ? text() : 'this version of the lab does not support .sidsong files');
    postMessage({ type: 'notes', song: JSON.parse(text()) });
    if (x.notes_instruments()) postMessage({ type: 'instruments', instruments: JSON.parse(text()) });
    return;
  }
  put(m.tune);
  if (!x.notes_begin(m.tune.length, m.song, m.seconds)) throw new Error(text());
  let progress = 0;
  while (progress < 1) {
    progress = x.notes_step(100);
    postMessage({ type: 'progress', progress });
  }
  if (!x.notes_finish()) throw new Error(text());
  postMessage({ type: 'notes', song: JSON.parse(text()) });
  // The instruments as the front page's synth plays them, for the keyboard.
  if (x.notes_instruments && x.notes_instruments()) postMessage({ type: 'instruments', instruments: JSON.parse(text()) });
}

// After the notes, in the same worker: the analyzer's song is still here.
// With edits (the lab's instrument editor): the tune's writes, then the edited lines.
function replay(m) {
  // The first chip's writes, the other chips', then the edited lines.
  const part = (words) => new Uint8Array(words.buffer, words.byteOffset, words.byteLength);
  const original = part(m.original), extra = part(m.extra || new Uint32Array(0));
  const edits = m.edits !== undefined ? new TextEncoder().encode(m.edits) : new Uint8Array(0);
  const all = new Uint8Array(original.length + extra.length + edits.length);
  all.set(original);
  all.set(extra, original.length);
  all.set(edits, original.length + extra.length);
  put(all);
  const made = m.edits !== undefined ? x.replay_edit(original.length / 8, extra.length / 8, edits.length) : x.replay_make(original.length / 8, extra.length / 8);
  if (!made) throw new Error(text());
  const writes = words(x.replay_writes(), x.replay_writes_length());
  const frames = words(x.replay_frames(), x.replay_frames_length());
  const others = words(x.replay_extra(), x.replay_extra_length());
  postMessage({ type: 'replay', writes, frames, extra: others, match: JSON.parse(text()), edits: m.edits }, [writes.buffer, frames.buffer, others.buffer]);
}

// Fed with the recording as it comes in; half a second of it at a time, so the page hears
// often how far it is.
function states(m) {
  put(new Uint8Array(m.writes.buffer, m.writes.byteOffset, m.writes.byteLength));
  x.state_run(m.writes.length / 2, m.end);
  const blobs = bytes(x.state_blobs(), x.state_blobs_length());
  const points = bytes(x.state_points(), x.state_points_length());
  postMessage({ type: 'states', mos8580, blobs, points }, [blobs.buffer, points.buffer]);
}

// A few milliseconds of the voices and the filter, from a saved state and the writes since.
function scope(m) {
  put(m.input);
  const at = x.scope_run(m.state, (m.input.length - m.state) / 8, m.from, m.step, m.points, m.muted);
  const levels = at ? new Float32Array(x.memory.buffer, at, m.points * m.traces).slice() : null;
  postMessage({ type: 'scope', levels }, levels ? [levels.buffer] : []);
}

// The same for the keyboard's chip, known by its registers and envelope levels.
function held(m) {
  put(m.held);
  const at = x.scope_held(m.mos8580, m.step, m.points);
  const levels = at ? new Float32Array(x.memory.buffer, at, m.points * m.traces).slice() : null;
  postMessage({ type: 'scope', levels }, levels ? [levels.buffer] : []);
}

function exportTune(m) {
  const at = x.export_file(m.tune.length);
  if (!at) throw new Error('the file is too large');
  new Uint8Array(x.memory.buffer, at, m.tune.length).set(m.tune);
  const message = () => new TextDecoder().decode(bytes(x.export_message(), x.export_message_length()));
  if (!x.export_begin(m.song, m.seconds, m.extras)) throw new Error(message());
  for (let done = 0, told = 0; done < 1;) {
    done = x.export_step();
    if (done - told >= 0.01) postMessage({ type: 'progress', progress: told = done });
  }
  const length = x.export_finish();
  if (!length) throw new Error(message());
  const archive = bytes(x.export_data(), length);
  postMessage({ type: 'archive', archive, summary: message() }, [archive.buffer]);
}

let mos8580 = 0;
onmessage = (e) => {
  const m = e.data;
  try {
    if (m.module) x = new WebAssembly.Instance(m.module, {}).exports;
    // The machine the recording is of; the export's wasm has no such call and needs none.
    if (m.clock && x.lab_clock) x.lab_clock(m.clock);
    if (m.job === 'tracks') {
      // A song's tracks that the whole synth plays, as their sound; nothing where it has none.
      put(m.sidsong);
      if (!x.song_tracks || !x.song_tracks(m.sidsong.length)) { const why = x.song_tracks ? text() : ''; postMessage(why ? { type: 'failed', text: why } : { type: 'tracks', samples: null }); }
      else { const samples = new Int16Array(x.memory.buffer, x.song_tracks_data(), x.song_tracks_length()).slice(); postMessage({ type: 'tracks', samples, ...JSON.parse(text()) }, [samples.buffer]); }
    }
    else if (m.job === 'trace') trace(m);
    else if (m.job === 'notes') notes(m);
    else if (m.job === 'grain') {
      // One note of an instrument of the song this worker analyzed, for the page's grains.
      // Its failure is its own answer: 'failed' means the notes or their replay to the page.
      try {
        if (!x.grains_instrument || !x.grains_instrument(m.patch, m.mos8580)) throw new Error(x.grains_instrument ? text() : 'this version of the lab does not support grains');
        const writes = words(x.grains_instrument_writes(), x.grains_instrument_writes_length());
        postMessage({ type: 'grain', patch: m.patch, run: m.run, also: m.also, writes, ...JSON.parse(text()) }, [writes.buffer]);
      } catch (err) { postMessage({ type: 'grain', patch: m.patch, run: m.run, also: m.also, error: String(err && err.message || err) }); }
    }
    else if (m.original) replay(m);
    else if (m.job === 'export') exportTune(m);
    else if (m.job === 'states') {
      mos8580 = m.mos8580;
      x.state_begin(mos8580);
      postMessage({ type: 'sizes', size: x.state_size(), interval: x.state_interval(), point: x.point_interval() });
    } else if (m.writes) states(m);
    else if (m.held) held(m);
    else if (m.input) scope(m);
  } catch (err) {
    postMessage({ type: 'failed', text: String(err && err.message || err) });
  }
};
