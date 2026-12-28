// Main thread: runs the plugin's own panel in the page. The wasm module draws the panel
// and decides what pointer and key events do; this file copies its picture to a canvas
// and its parameter values and held keys to the audio thread (player-worklet.js), where a
// second instance of the same module is the instrument. The exports are documented in
// crates/sid-web/src/lib.rs. Without wasm or with scripts off, the screenshot stays.
(async () => {
  const VERSION = '2026.12.5.34';
  const PANEL_WIDTH = 480, PANEL_HEIGHT = 422;
  const FULLSCREEN_KEY = 'KeyF';  // not one of the panel's note keys
  // The demo's recordings: starting one stops the other, so they are heard in turn.
  const recordings = [...document.querySelectorAll('.flow audio')];
  for (const one of recordings) {
    one.addEventListener('play', () => recordings.forEach((other) => { if (other !== one) other.pause(); }));
  }
  const figure = document.querySelector('figure.shot');
  if (!figure || !window.WebAssembly || !window.ResizeObserver) return;

  // A crash in the wasm leaves it in an unknown state: it is not called again, the notes
  // and the tune it had going are ended, and the page says so. The sound is another instance.
  let broken = false, audio = null, node = null, ready = false, sent = '', last = null;
  const guard = (exports) => {
    const calls = {};
    for (const [name, one] of Object.entries(exports)) {
      calls[name] = typeof one !== 'function' ? one : (...values) => {
        if (broken) return 0;
        try { return one(...values); } catch (err) { stopPanel(err); return 0; }
      };
    }
    return calls;
  };

  let bytes, x;
  try {
    const response = await fetch('undead_sid.wasm?v=' + VERSION);
    if (!response.ok) return;
    bytes = await response.arrayBuffer();
    x = guard((await WebAssembly.instantiate(bytes, {})).instance.exports);
  } catch (err) {
    return;
  }

  const canvas = document.createElement('canvas');
  canvas.tabIndex = 0;
  canvas.setAttribute('role', 'application');
  canvas.setAttribute('aria-label', 'The UndeadSID panel, playable. Z to M and Q to P play notes.');
  figure.insertBefore(canvas, figure.firstChild);
  figure.classList.add('live');
  const context = canvas.getContext('2d');
  const status = figure.querySelector('.audio-status');
  const say = (text) => { if (status) status.textContent = text; };

  // The backing store has one pixel per device pixel, so the browser never rescales the
  // picture; the panel scales itself, as it does in a host's window.
  let width = 0, height = 0, force = true;
  const measure = () => {
    const ratio = window.devicePixelRatio || 1;
    // The page gives the canvas the panel's shape; fullscreen gives it the screen's, and
    // the panel centers itself in whatever it gets, as it does in a host's window.
    const w = Math.max(1, Math.round(canvas.clientWidth * ratio));
    const h = Math.max(1, Math.round((canvas.clientHeight || canvas.clientWidth * PANEL_HEIGHT / PANEL_WIDTH) * ratio));
    if (w === width && h === height) return;
    const first = width === 0;
    width = w; height = h;
    canvas.width = w; canvas.height = h;
    if (first) {
      x.ui_init(w, h);
      // The back of the panel names it.
      const at = x.ui_text(), text = new Uint8Array(x.memory.buffer, at, 32);
      for (let i = 0; i < VERSION.length; i++) text[i] = VERSION.charCodeAt(i);
      x.ui_build(VERSION.length);
    } else x.ui_resize(w, h);
    force = true;
  };
  measure();
  new ResizeObserver(measure).observe(canvas);
  // Zooming the page changes the device pixel ratio without changing the canvas's CSS size.
  window.addEventListener('resize', measure);

  // ---- fullscreen: the canvas alone, filling the screen. Esc or F leaves it.
  const enter = canvas.requestFullscreen || canvas.webkitRequestFullscreen;
  const leave = document.exitFullscreen || document.webkitExitFullscreen;
  const fullscreen = () => (document.fullscreenElement || document.webkitFullscreenElement) === canvas;
  const toggleFullscreen = () => {
    if (!enter || !leave) return;
    try {
      const done = fullscreen() ? leave.call(document) : enter.call(canvas);
      if (done && done.catch) done.catch(() => {});
    } catch (err) { /* refused by the browser: stay as we are */ }
    canvas.focus({ preventScroll: true });
  };
  const button = figure.querySelector('.fullscreen');
  if (button) {
    if (enter && leave) button.addEventListener('click', toggleFullscreen);
    else button.hidden = true;
  }
  for (const name of ['fullscreenchange', 'webkitfullscreenchange']) document.addEventListener(name, measure);

  // ---- audio: started by the first click or key, as browsers require
  function stopPanel(err) {
    broken = true;
    console.error(err);
    if (node) {
      if (last) node.port.postMessage({ ...last, keys: [0, 0, 0, 0] });
      node.port.postMessage({ type: 'preview', reset: true });
    }
    // The tune may be why, and would be read again after a reload.
    remember(null);
    say('The panel stopped. Reload the page to go on. If a tune was just loaded, it cannot be played here.');
  }
  const count = x.ui_value_count();
  const sync = () => {
    if (!ready || broken) return;
    const values = new Float64Array(x.memory.buffer, x.ui_values(), count).slice();
    const keys = Array.from(new Uint32Array(x.memory.buffer, x.ui_keys(), 4));
    // The register program of a tune patch, when the panel's PROGRAM switch is on.
    const program = new Uint8Array(x.memory.buffer, x.ui_program(), x.program_message_length()).slice();
    if (broken) return;
    // How often the grains page asked for its note again.
    const captures = x.ui_captures();
    const now = values.join() + '|' + keys.join() + '|' + program.join() + '|' + captures;
    if (now === sent) return;
    sent = now;
    last = { type: 'state', values, keys, program, captures };
    node.port.postMessage(last);
  };
  const start = async () => {
    if (audio) {
      if (audio.state === 'suspended') audio.resume();
      return;
    }
    const AudioContext = window.AudioContext || window.webkitAudioContext;
    if (!AudioContext || !window.AudioWorkletNode) { say('This browser cannot play the sound.'); return; }
    audio = new AudioContext({ latencyHint: 'interactive' });
    // Asked for here, inside the click or key press: Safari refuses it after the await.
    if (audio.state === 'suspended') audio.resume();
    try {
      await audio.audioWorklet.addModule('player-worklet.js?v=' + VERSION);
      node = new AudioWorkletNode(audio, 'undead-sid', { numberOfInputs: 0, outputChannelCount: [2] });
    } catch (err) {
      say('The sound could not start: ' + err.message);
      return;
    }
    node.port.onmessage = (e) => {
      const m = e.data;
      if (broken) return;
      if (m.type === 'ready') {
        ready = true;
        x.ui_rate(m.rate);
        say('Sound is on.');
        sync();
      } else if (m.type === 'monitor') {
        const n = Math.min(m.samples.length, x.ui_sample_capacity());
        new Float32Array(x.memory.buffer, x.ui_samples(), n).set(m.samples.subarray(0, n));
        x.ui_monitor(n, m.envelopes, m.notes[0], m.notes[1], m.notes[2]);
        new Uint8Array(x.memory.buffer, x.ui_chips(), x.chip_message_length()).set(m.chips);
        x.ui_chips_written();
      } else if (m.type === 'stopped') {
        ready = false;
        say('The sound stopped: ' + m.text);
      }
    };
    node.connect(audio.destination);
    node.port.postMessage({ type: 'wasm', bytes: bytes.slice(0) });
  };

  // ---- pointer
  const move = (e) => {
    const box = canvas.getBoundingClientRect();
    if (box.width > 0 && box.height > 0) {
      x.ui_pointer((e.clientX - box.left) * width / box.width, (e.clientY - box.top) * height / box.height, e.shiftKey ? 1 : 0);
    }
  };
  canvas.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    start();
    canvas.focus({ preventScroll: true });
    try { canvas.setPointerCapture(e.pointerId); } catch (err) { /* the pointer is already gone */ }
    move(e);
    x.ui_button(1, performance.now());
    sync();
    e.preventDefault();
  });
  canvas.addEventListener('pointermove', (e) => { move(e); sync(); });
  const release = (e) => {
    if (e.type === 'pointerup' && e.button !== 0) return;
    move(e);
    x.ui_button(0, performance.now());
    // A finger that lifts is not hovering anywhere.
    if (e.pointerType !== 'mouse') x.ui_leave();
    sync();
  };
  canvas.addEventListener('pointerup', release);
  canvas.addEventListener('pointercancel', release);
  canvas.addEventListener('pointerleave', () => x.ui_leave());

  // ---- a dropped .sid file: its instruments join the patch selector. The file never
  // leaves the page; the wasm runs the tune's code to find them.
  canvas.addEventListener('dragover', (e) => { e.preventDefault(); if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy'; });
  const take = async (dropped) => {
    if (!dropped) return;
    let data = new Uint8Array(0);
    // Larger than any tune: hand over nothing, and the panel says what it thinks of that.
    if (dropped.size <= 1 << 20) {
      try { data = new Uint8Array(await dropped.arrayBuffer()); } catch (err) { /* unreadable: as above */ }
    }
    remember(give(dropped.name, data) ? { name: dropped.name, data } : null);
  };
  canvas.addEventListener('drop', (e) => {
    e.preventDefault();
    take(e.dataTransfer && e.dataTransfer.files && e.dataTransfer.files[0]);
  });
  // The same by a button, for a phone or a tablet, where nothing can be dragged in. The
  // input is hidden from view but not from layout (a display:none input does not open
  // the chooser in every mobile browser; inferred, not tried on one). It takes any file: a type filter greys tunes out where the system does not know
  // the extension, and the panel says what it thinks of a file that is no tune.
  const importButton = figure.querySelector('.import');
  const importInput = figure.querySelector('.import-file');
  if (importButton && importInput) {
    importButton.addEventListener('click', () => importInput.click());
    importInput.addEventListener('change', () => {
      const chosen = importInput.files && importInput.files[0];
      // Emptied, so choosing the same file again is a change too.
      importInput.value = '';
      start();
      take(chosen);
    });
  }

  // The demo's tune, put on the panel as if it had been dropped there.
  for (const demoLoad of document.querySelectorAll('.demo-load')) {
    demoLoad.hidden = false;
    demoLoad.addEventListener('click', async () => {
      start();
      try {
        const response = await fetch('demo/clean_room.sid');
        if (!response.ok) return;
        take(new File([await response.arrayBuffer()], 'clean_room.sid'));
        if (!figure.contains(demoLoad)) figure.scrollIntoView({ behavior: 'smooth', block: 'start' });
      } catch (err) {
        // Offline or blocked: the download link beside the button still works.
      }
    });
  }

  // Hands a file to the panel as a drop. Returns whether it is a tune, which can be
  // exported and is worth remembering; a patch bank or anything else is neither.
  function give(fileName, data) {
    const name = fileName.replace(/[^\x20-\x7e]/g, '?').slice(0, 32);
    const at = x.ui_file(data.length);
    if (!at && data.length > 0) return false;
    if (data.length > 0) new Uint8Array(x.memory.buffer, at, data.length).set(data);
    const text = new Uint8Array(x.memory.buffer, x.ui_text(), 32);
    for (let i = 0; i < name.length; i++) text[i] = name.charCodeAt(i);
    const taken = x.ui_drop(name.length);
    sync();
    const magic = String.fromCharCode(...data.subarray(0, 4));
    const isTune = !!taken && (magic === 'PSID' || magic === 'RSID');
    offerExport(isTune ? { name: fileName, data } : null);
    return isTune;
  }

  // ---- the dropped tune outlives a reload: it is kept in this tab's session storage,
  // which the browser empties when the tab closes. It never leaves the browser.
  const STORE_KEY = 'undead-sid.tune';
  function remember(kept) {
    try {
      if (!kept) { sessionStorage.removeItem(STORE_KEY); return; }
      let binary = '';
      for (let i = 0; i < kept.data.length; i += 0x8000) binary += String.fromCharCode(...kept.data.subarray(i, i + 0x8000));
      sessionStorage.setItem(STORE_KEY, JSON.stringify({ name: kept.name, data: btoa(binary) }));
    } catch (err) {
      // No storage, or no room in it: the tune is simply not there after a reload.
      try { sessionStorage.removeItem(STORE_KEY); } catch (err2) { /* no storage at all */ }
    }
  }

  // ---- export: the dropped tune as a MIDI file plus its instruments, in one archive
  // made here in the page (agent_docs/plan-song-export.md). Nothing is uploaded.
  const EXPORT_SECONDS = 60;
  const exportBox = figure.querySelector('.export');
  const exportLength = exportBox && exportBox.querySelector('select.export-length');
  const exportButton = exportBox && exportBox.querySelector('button:not(.forget)');
  const forgetButton = exportBox && exportBox.querySelector('button.forget');
  // The fallback is for a cached page from before the boxes had classes.
  const exportReference = exportBox && (exportBox.querySelector('input.with-sound') || exportBox.querySelector('input:not([class])'));
  const exportReaper = exportBox && exportBox.querySelector('input.with-reaper');
  const exportSamples = exportBox && exportBox.querySelector('input.with-samples');
  const exportAbleton = exportBox && exportBox.querySelector('input.with-ableton');
  const exportStatus = exportBox && exportBox.querySelector('.export-status');
  const exportNote = figure.querySelector('.export-note');
  let tune = null, exporting = false;
  const exportSay = (text) => { if (exportStatus) { exportStatus.textContent = text; exportStatus.title = text; } };
  const message = () => String.fromCharCode(...new Uint8Array(x.memory.buffer, x.export_message(), x.export_message_length()));
  function offerExport(next) {
    tune = next;
    if (!exportBox || !x.export_begin) return;
    exportBox.hidden = !tune;
    if (exportNote) exportNote.hidden = !tune;
    exportSay('');
  }
  const runExport = async () => {
    if (!tune || exporting) return;
    exporting = true;
    exportButton.disabled = true;
    try {
      const source = tune;
      const at = x.export_file(source.data.length);
      if (!at) { exportSay('The file is too large.'); return; }
      new Uint8Array(x.memory.buffer, at, source.data.length).set(source.data);
      // Bit 0: the tune's own sound. Bit 1: a REAPER project. Bit 2: its samples alone.
      // Bit 3: an Ableton Live set.
      const extras = (exportReference && exportReference.checked ? 1 : 0) | (exportReaper && exportReaper.checked ? 2 : 0) | (exportSamples && exportSamples.checked ? 4 : 0) | (exportAbleton && exportAbleton.checked ? 8 : 0);
      // The subsong the panel's stepper is on.
      const song = x.ui_song ? x.ui_song() : 0;
      const seconds = Number(exportLength && exportLength.value) || EXPORT_SECONDS;
      if (!x.export_begin(song, seconds, extras)) {
        exportSay('Not exported: ' + message());
        return;
      }
      // A slice at a time, so the panel keeps drawing and playing in between.
      for (;;) {
        const done = x.export_step();
        if (broken) { exportSay('Not exported: the panel stopped.'); return; }
        if (done >= 1) break;
        exportSay('Exporting: ' + Math.round(done * 100) + '%');
        await new Promise((resolve) => setTimeout(resolve, 0));
      }
      // The last step packs the files, the Live set among them: say so first.
      exportSay('Exporting: packing');
      await new Promise((resolve) => setTimeout(resolve, 30));
      const length = x.export_finish();
      if (!length) { exportSay('Not exported: ' + message()); return; }
      const archive = new Uint8Array(x.memory.buffer, x.export_data(), length).slice();
      const summary = message();
      x.export_clear();
      const base = source.name.replace(/\.[^.]*$/, '').replace(/[^A-Za-z0-9-]+/g, '_').replace(/^_+|_+$/g, '').slice(0, 40) || 'tune';
      const link = document.createElement('a');
      link.href = URL.createObjectURL(new Blob([archive], { type: 'application/zip' }));
      link.download = base + (song ? '-' + (song + 1) : '') + '-undeadsid.zip';
      document.body.appendChild(link);
      link.click();
      link.remove();
      setTimeout(() => URL.revokeObjectURL(link.href), 60000);
      exportSay(summary + ': ' + link.download);
    } catch (err) {
      exportSay('Not exported: ' + err.message);
    } finally {
      exporting = false;
      exportButton.disabled = false;
    }
  };
  if (exportButton) exportButton.addEventListener('click', runExport);
  // The tune off the panel and out of the storage: nothing of it stays in the page.
  if (forgetButton) forgetButton.addEventListener('click', () => {
    if (exporting) return;
    remember(null);
    if (x.ui_forget) x.ui_forget();
    sync();
    offerExport(null);
  });

  // The tune kept from before a reload, now that everything a drop touches exists.
  try {
    const kept = JSON.parse(sessionStorage.getItem(STORE_KEY) || 'null');
    if (kept && typeof kept.name === 'string' && typeof kept.data === 'string') {
      const binary = atob(kept.data);
      const data = new Uint8Array(binary.length);
      for (let i = 0; i < binary.length; i++) data[i] = binary.charCodeAt(i);
      if (!give(kept.name, data)) remember(null);
    }
  } catch (err) { /* nothing kept, or not readable: start as a fresh page */ }

  // ---- keys, while the panel has the focus. Keys the panel does not use stay the page's.
  const key = (e, down) => {
    const code = e.code || '';
    const text = new Uint8Array(x.memory.buffer, x.ui_text(), 32);
    if (code.length === 0 || code.length > text.length) return;
    for (let i = 0; i < code.length; i++) text[i] = code.charCodeAt(i) & 0x7f;
    const plain = !(e.ctrlKey || e.altKey || e.metaKey);
    if (x.ui_key(code.length, down ? 1 : 0, e.repeat ? 1 : 0, plain ? 1 : 0)) {
      if (down) start();
      sync();
      e.preventDefault();
    } else if (down && plain && !e.repeat && code === FULLSCREEN_KEY) {
      toggleFullscreen();
      e.preventDefault();
    }
  };
  canvas.addEventListener('keydown', (e) => key(e, true));
  canvas.addEventListener('keyup', (e) => key(e, false));
  // No note outlives the focus or the visible page: its key-up would never arrive.
  const quiet = () => { x.ui_blur(); sync(); };
  canvas.addEventListener('blur', quiet);
  document.addEventListener('visibilitychange', () => { if (document.hidden) quiet(); });

  // ---- a tune the panel's PLAY button plays
  // The panel renders it here on the main thread. Each frame the page takes as many
  // samples as the audio clock has moved on, a little ahead, and sends them to the
  // audio thread, which adds them to its output.
  const PREVIEW_AHEAD = 0.15;
  let carried = 0, carriedFrom = 0, carriedCount = 0;
  const carry = () => {
    if (!x.ui_preview_playing || !ready || !node) return;
    const playing = x.ui_preview_playing();
    if (playing !== carried) {
      // Another tune, or none: what the audio thread still holds is not played.
      carried = playing;
      carriedFrom = audio.currentTime;
      carriedCount = 0;
      node.port.postMessage({ type: 'preview', reset: true });
    }
    if (!playing) return;
    const due = Math.floor((audio.currentTime - carriedFrom) * audio.sampleRate);
    const want = due + Math.floor(PREVIEW_AHEAD * audio.sampleRate) - carriedCount;
    const n = want > 0 ? x.ui_preview(want) : 0;
    carriedCount += n;
    x.ui_preview_held(Math.max(0, carriedCount - due));
    if (!n) return;
    const samples = new Float32Array(x.memory.buffer, x.ui_preview_data(), n).slice();
    node.port.postMessage({ type: 'preview', samples }, [samples.buffer]);
  };

  // ---- picture
  const frame = () => {
    if (x.ui_draw(force ? 1 : 0, performance.now())) {
      force = false;
      // A fresh view every time: the wasm memory's buffer is replaced when it grows.
      context.putImageData(new ImageData(new Uint8ClampedArray(x.memory.buffer, x.ui_pixels(), width * height * 4), width, height), 0, 0);
    }
    if (broken) return;
    sync();
    carry();
    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
})();
