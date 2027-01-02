// The lab page: a tune as a recording that can be looked at and played from any point.
// Workers (lab-worker.js) run the tune, the analyzer and the chip; lab-worklet.js plays.
// This file holds what they found and draws it. Times are chip cycles throughout.
const VERSION = '2027.1.1.3';
import { edited } from './lab-edited.js?v=2027.1.1';   // shared with lab-worklet.js
let CLOCK = 985248;         // of the machine the tune at hand is for: PAL, or NTSC once its recording says so
const FRAME_WORDS = 10;     // crates/sid-lab/src/trace.rs
const POINT_BYTES = 5;      // crates/sid-lab/src/state.rs
const COLORS = 8;           // instruments with a color of their own, the most used first
const NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const START = 0, END = 1, VOICE = 2, ROOT = 3, CENTS = 4, PATCH = 5, TIED = 6, RESTRUCK = 8, CHIP = 9;

const $ = (id) => document.getElementById(id);
// Which build of the page this is: the script's own, so an old copy kept by the browser shows.
$('build').textContent = VERSION;
const el = Object.fromEntries(['sids', 'boxTool', 'groupBar', 'groupText', 'groupDown12', 'groupDown', 'groupUp', 'groupUp12', 'groupOff', 'machine0', 'machine1', 'filterFree', 'filterCurve', 'filterRows', 'speed', 'pitch', 'editsOff', 'lab', 'open', 'file', 'title', 'by', 'caveat', 'songs', 'songBack', 'song', 'songOn', 'length', 'forget', 'exportOpen', 'exportBar', 'withReaper', 'withAbleton', 'withSound', 'withSamples', 'exportRun', 'exportStatus', 'play', 'time', 'mix', 'loop', 'chip0', 'chip1', 'take0', 'take1', 'match', 'matchNote', 'byInstrument', 'byVoice', 'zoomOut', 'zoomIn', 'zoomAll', 'follow', 'volume', 'status', 'empty', 'bench', 'instruments', 'muteBar', 'muteAll', 'unmute', 'overview', 'lanes', 'tip', 'legend', 'noteBack', 'noteOn', 'noteLoop', 'note', 'regTime', 'registers', 'waveforms'].map((id) => [id, $(id)]));
// The keyboard (lab-keys.js), what the analyzer gave for it until it is there, and its chip
// while it sounds: { registers, envelopes }.
let keyboard = null, instrumentsMade = null, live = null;
// The instrument editor (lab-edit.js): the tune's sounds as the analyzer made them, the edited
// lines by instrument ({ index: { line, original } }), the one being edited, and where the
// edits are kept (the tune's MD5 and subsong). md5Of comes with the folder browser.
let editor = null, soundsMade = null, edits = {}, editing = -1, editKey = null, md5Of = null, editWindow = null;
// The notes' worker, which keeps the song for the edits' replays; the edits the extracted take
// plays, as sent.
let songWorker = null, replayed = '', replaying = false, replayTimer = 0;
const make = (tag, props = {}, ...children) => {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children);
  return node;
};
// One of the drawings at the top of lab.html. With a name it stands for a word.
const SVG = 'http://www.w3.org/2000/svg';
function icon(name, title) {
  const svg = document.createElementNS(SVG, 'svg'), use = document.createElementNS(SVG, 'use');
  use.setAttribute('href', '#i-' + name);
  svg.setAttribute('class', 'icon');
  if (title) { svg.setAttribute('role', 'img'); svg.setAttribute('aria-label', title); } else svg.setAttribute('aria-hidden', 'true');
  svg.append(use);
  return svg;
}

// ---- words for numbers ----

const hex = (value, digits = 2) => '$' + value.toString(16).toUpperCase().padStart(digits, '0');
const noteName = (midi) => NAMES[((midi % 12) + 12) % 12] + (Math.floor(midi / 12) - 1);
const registerHz = (register) => register * CLOCK / 16777216;
const registerMidi = (register) => 69 + 12 * Math.log2(registerHz(register) / 440);
const signed = (value) => (value < 0 ? '−' : '+') + Math.abs(value);
const seconds = (cycles) => cycles / CLOCK;
const plural = (count, word) => count + ' ' + word + (count === 1 ? '' : 's');
function clock(cycles) {
  const s = Math.max(0, seconds(cycles));
  return Math.floor(s / 60) + ':' + (Math.floor(s % 60 * 100) / 100).toFixed(2).padStart(5, '0');
}
const milliseconds = (cycles) => {
  const ms = seconds(cycles) * 1000;
  return ms >= 1000 ? (ms / 1000).toFixed(2) + ' s' : ms.toFixed(Math.abs(ms) < 10 ? 2 : 0) + ' ms';
};
// The envelope times of the data sheet, for a 1 MHz clock. Decay and release take three
// times as long as the attack of the same number.
const ATTACK = [2, 8, 16, 24, 38, 56, 68, 80, 100, 250, 500, 800, 1000, 3000, 5000, 8000];
const span = (ms) => ms >= 1000 ? ms / 1000 + ' s' : ms + ' ms';
const envelopeText = (ad, sr) => 'attack ' + span(ATTACK[ad >> 4]) + ', decay ' + span(ATTACK[ad & 15] * 3) + ', sustain ' + (sr >> 4) + '/15, release ' + span(ATTACK[sr & 15] * 3);
function waveText(control) {
  const waves = [[0x10, 'triangle'], [0x20, 'saw'], [0x40, 'pulse'], [0x80, 'noise']].filter(([bit]) => control & bit).map(([, name]) => name);
  const extra = [[0x04, 'ring'], [0x02, 'sync'], [0x08, 'test']].filter(([bit]) => control & bit).map(([, name]) => name);
  return [waves.join('+') || 'no waveform', ...extra].join(', ');
}
const modeText = (mode) => [[0x10, 'low-pass'], [0x20, 'band-pass'], [0x40, 'high-pass']].filter(([bit]) => mode & bit).map(([, name]) => name).join(' + ') || 'no output';

// ---- the recording ----

// There are two: the tune's own, and the analyzer's notes played back. These variables
// hold the one that is heard and drawn; 'takes' has both, as objects of the same names.
let tune = null;          // {bytes, name}
let about = null;
let found = null;   // what the recording says about the tune: crates/sid-lab/src/findings.rs
let song = 0;
let writes, writeCount, frames, frameCount, end, complete;
let points, pointCount, states, stateSize, ready;   // by chip, 6581 and 8580
let interval = 98280, point = 4914;
let score = null;         // the analyzer's answer
let staff = false;        // the timeline's notes as a staff, not a piano roll
let tracker = false;      // or as a tracker's rows
let meter = null;         // the staff's beat: { step, swing, origin, fit, beats, shift }, calls a sixteenth and where the bars are
let noise = [];           // per note, whether it is played with noise
// 0 the tune's own first chip, 1 the extracted notes, 2 and 3 the tune's second and third
// chip: looked at, never sent to the audio thread, which has their writes as 'extra'.
let takes = [];
let shown = 0;            // the chip the page shows, 0 the first
let scores = [], founds = [], matches = [];   // by chip
let workersStarted = 0;   // for this tune
let take = 0;
let match = null;         // how far the second is the first, and when its notes start
let workers = [];
let mos8580 = 0;
let progress = {};

// Set where the grains are (below): this runs once before they exist.
let grainsClear = () => {};
// The instrument that the tune's own notes play as grains, on the chip shown, or -1: its
// voice is left out of the tune while they do (mutesFor).
let grainsSongOf = -1;
// More instruments that the tune's notes play as grains with it: the ones picked in the
// list (Ctrl and a click), each with { note } once its note is made and it plays.
const grainsAlso = new Map();
const GRAINS_ALSO_MOST = 3;
// A song's tracks that the whole synth plays, as sound: {samples, rate}.
let synthTracks = null;

function clearRecording() {
  grainsClear();
  keyboard?.instruments(null);
  instrumentsMade = null;
  soundsMade = null; edits = {}; editKey = null;
  songWorker = null; replayed = ''; replaying = false; clearTimeout(replayTimer);
  closeEditor();
  live = null;
  for (const worker of workers) worker.terminate();
  workers = [];
  about = null; score = null; noise = []; found = null; meter = null;
  writes = new Uint32Array(1 << 16); writeCount = 0;
  frames = new Uint32Array(1 << 14); frameCount = 0;
  end = 0; complete = false;
  points = [new Uint8Array(1 << 14), new Uint8Array(1 << 14)]; pointCount = [0, 0];
  states = [[], []]; stateSize = 0; ready = [0, 0];
  take = 0; match = null; shown = 0; scores = []; founds = []; matches = [];
  // 'extra': the writes to a tune's second and third chip, in parts, for the sound alone.
  takes = [{ writes, writeCount, frames, frameCount, end, complete, points, pointCount, states, ready, asked: [false, false], extra: [] }];
  workersStarted = 0;
  progress = { trace: 0, notes: 0 };
}
clearRecording();

// What the page shows: the take that plays, or another chip of the tune.
function look() {
  ({ writes, writeCount, frames, frameCount, end, complete, points, pointCount, states, ready } = takes[viewed()]);
}
// Where a chip's recording is in 'takes': the tune's own at 0, 2 and 3, the extracted notes'
// at 1, 4 and 5.
const takeOf = (which, chip) => chip ? 1 + chip + 2 * which : which;
const viewed = () => take && shown && !takes[takeOf(1, shown)] ? takeOf(0, shown) : takeOf(take, shown);
// A recording of another chip, as the audio thread knows it: the take and which of its others.
const otherOf = (index) => ({ take: index >= 4 ? 1 : 0, other: index % 2 });
const blank = () => ({ writes: new Uint32Array(1 << 16), writeCount: 0, frames: new Uint32Array(1 << 14), frameCount: 0, end: 0, complete: false, points: [new Uint8Array(1 << 14), new Uint8Array(1 << 14)], pointCount: [0, 0], states: [[], []], ready: [0, 0], asked: [false, false], built: 0, from: 0, registers: new Uint8Array(25) });

// The other chips' recordings, from the writes the recorder gives apart ('extra') and the
// first chip's calls: a frame is the call's cycle, its first write, what it left in the
// registers with the volume's changes, and the call's time, as crates/sid-lab/src/trace.rs
// makes the first chip's.
function addOthers(extra, which = 0) {
  const first = takes[which];
  for (let chip = 1; chip < (about?.chips || 1); chip++) {
    const it = takes[takeOf(which, chip)] ||= blank();
    if (extra?.length) {
      const own = [];
      for (let i = 0; i < extra.length; i += 2) if (extra[i + 1] >>> 16 === chip) own.push(extra[i], extra[i + 1] & 0xFFFF);
      it.writes = appended(it.writes, it.writeCount * 2, own);
      it.writeCount += own.length / 2;
    }
    if (it.frames.length < first.frameCount * FRAME_WORDS) {
      const larger = new Uint32Array(Math.max(it.frames.length * 2, first.frameCount * FRAME_WORDS));
      larger.set(it.frames);
      it.frames = larger;
    }
    for (let f = it.built; f < first.frameCount; f++) {
      // The last call may get more writes with the next part: it is made again then.
      const open = f + 1 >= first.frameCount, until = open ? Infinity : first.frames[(f + 1) * FRAME_WORDS];
      const registers = open ? it.registers.slice() : it.registers, tail = new Uint8Array(28);
      let i = it.from, changes = 0, low = registers[24] & 15, high = low;
      for (; i < it.writeCount && it.writes[i * 2] < until; i++) {
        const register = it.writes[i * 2 + 1] & 255, value = it.writes[i * 2 + 1] >> 8 & 255;
        if (register === 24 && (value ^ registers[24]) & 15) { changes = Math.min(255, changes + 1); low = Math.min(low, value & 15); high = Math.max(high, value & 15); }
        if (register < 25) registers[register] = value;
      }
      tail.set(registers);
      tail.set([changes, low, high], 25);
      const at = f * FRAME_WORDS;
      it.frames[at] = first.frames[at];
      it.frames[at + 1] = it.from;
      it.frames.set(new Uint32Array(tail.buffer), at + 2);
      it.frames[at + 9] = first.frames[at + 9];
      if (!open || first.complete) { it.built = f + 1; it.from = i; }
    }
    it.frameCount = first.frameCount; it.end = first.end; it.complete = first.complete;
  }
}

// One chip's notes of the analyzer's song. The instruments are all chips': each gets the
// count of its notes on this chip.
function scoreOf(song, chip) {
  const several = (about?.chips || 1) > 1;
  const notes = several ? song.notes.filter((note) => note[CHIP] === chip) : song.notes;
  const counts = new Map();
  for (const note of notes) counts.set(note[PATCH], (counts.get(note[PATCH]) || 0) + 1);
  return { ...song, notes, patches: several ? song.patches.map((patch, index) => ({ ...patch, count: counts.get(index) || 0 })) : song.patches,
    unnamed: notes.filter((note) => note[ROOT] < 0).length, longest: notes.reduce((most, note) => Math.max(most, note[END] - note[START]), 0) };
}

// Shows another chip of a tune made for several. The sound stays that of all chips; the
// mutes, the held registers, the transpositions and the extracted notes are the first chip's.
function setShown(which) {
  if (which === shown || which >= (about?.chips || 1)) return;
  if (grains || grainsMaking) grainsStop();   // they are of the chip that was shown
  voicesBy[shown] = mutedVoices;
  for (const it of rows) it.leave?.(shown);
  shown = which;
  chipEdits(shown);
  for (const it of rows) it.enter?.(shown);
  keyboard?.edit(edit);
  group.clear();
  // Before the first of its writes has come, it is empty.
  if (shown) { takes[1 + shown] ||= blank(); stateWorker(mos8580, viewed()); }
  look();
  match = matches[shown] || null;
  showMatch();
  score = scores[shown] || null;
  found = founds[shown] || null;
  selected = -1;
  if (score) {
    if (instrument >= 0 && !score.patches[instrument]?.count) instrument = -1;
    score.range = null;
    findNoise();
    if (complete) findUses();
  }
  for (const it of rows) it.last = -1;
  showInstruments();
  showNote();
  showFindings();
  showMutes();
  showEdits();
  updateButtons();
  overviewDirty = dirty = true;
  tell();
}

function setTake(which) {
  if (which === take || !takes[which]) return;
  take = which;
  if (shown) stateWorker(mos8580, viewed());
  look();
  sendChipEdits(false);
  mutesChanged();
  shiftsChanged();
  showNote();
  updateButtons();
  overviewDirty = dirty = true;
  tell();
}

function appended(array, count, more) {
  if (count + more.length > array.length) {
    const larger = new array.constructor(Math.max(array.length * 2, count + more.length));
    larger.set(array.subarray(0, count));
    array = larger;
  }
  array.set(more, count);
  return array;
}

// The first index in 0..count whose cycle is past the one given.
function after(count, cycleAt, cycle) {
  let low = 0, high = count;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (cycleAt(middle) <= cycle) low = middle + 1; else high = middle;
  }
  return low;
}
const frameCycle = (index) => frames[index * FRAME_WORDS];
const frameAt = (cycle) => Math.max(0, after(frameCount, frameCycle, cycle) - 1);
const writeAfter = (cycle) => after(writeCount, (index) => writes[index * 2], cycle);
// A byte the player's call left in a register. 25 to 27: the volume's changes, low and high.
const left = (frame, register) => frames[frame * FRAME_WORDS + 2 + (register >> 2)] >>> ((register & 3) * 8) & 255;
// The share of the time until the next call that the tune's code took in a call, 0 to 1.
const callLength = (frame) => frame + 1 < frameCount ? frameCycle(frame + 1) - frameCycle(frame) : frame > 0 ? frameCycle(frame) - frameCycle(frame - 1) : CLOCK / 50;
const busyCycles = (frame) => frames[frame * FRAME_WORDS + 9];
const busy = (frame) => Math.min(1, busyCycles(frame) / Math.max(1, callLength(frame)));
// The lane's top: the first of these that the busiest call fits under, so that a player
// that takes a twentieth of the frame is not a flat line.
let cpuOf = null, cpuTop = 1;
function cpuScale() {
  if (cpuOf === frames && cpuScale.count === frameCount) return cpuTop;
  let most = 0;
  for (let f = 0; f < frameCount; f++) most = Math.max(most, busy(f));
  cpuOf = frames; cpuScale.count = frameCount;
  return cpuTop = [0.02, 0.05, 0.1, 0.2, 0.5, 1].find((top) => most <= top) ?? 1;
}
const leftWord = (frame, register) => left(frame, register) | left(frame, register + 1) << 8;

// The registers at a cycle, and which of them this call of the player has written.
function registersAt(cycle) {
  const registers = new Uint8Array(25), lit = new Uint8Array(25);
  if (!frameCount) return { registers, lit };
  const frame = frameAt(cycle);
  if (frame > 0) for (let i = 0; i < 25; i++) registers[i] = left(frame - 1, i);
  for (let i = frames[frame * FRAME_WORDS + 1]; i < writeCount && writes[i * 2] <= cycle; i++) {
    const register = writes[i * 2 + 1] & 255;
    if (register < 25) { registers[register] = writes[i * 2 + 1] >> 8; lit[register] = 1; }
  }
  return { registers, lit };
}

function envelopeAt(voice, cycle) {
  const chip = pointCount[mos8580] ? mos8580 : 1 - mos8580;   // the same on both
  const index = Math.floor(cycle / point);
  return index < pointCount[chip] ? points[chip][index * POINT_BYTES + voice] : -1;
}

// ---- opening a tune ----

let module = null;
let scope = null;         // the same program again, for the filter's curve
let moduleBytes = null;
async function wasm() {
  if (!module) {
    const answer = await fetch('sid_lab.wasm?v=' + VERSION);
    if (!answer.ok) throw new Error('sid_lab.wasm: ' + answer.status);
    moduleBytes = await answer.arrayBuffer();
    module = await WebAssembly.compile(moduleBytes);
  }
  return module;
}

// The machine a file's header names: NTSC only if it says NTSC alone (version 2 and later).
const HEADER_FLAGS = 0x77;
const isSid = (bytes) => bytes.length >= 0x76 && /^[PR]SID$/.test(String.fromCharCode(...bytes.subarray(0, 4)));
// Sidplayer music, a .MUS file: no signature, so three lengths of voices that fit, each a
// whole number of two-byte commands, and a halt at the end of one (as `undead-sid`'s `looks_like`). The page's program says whether it can be played.
const isMus = (bytes) => {
  if (bytes.length < 8 || isSid(bytes) || isSong(bytes)) return false;
  const lengths = [0, 1, 2].map((voice) => bytes[2 + 2 * voice] | bytes[3 + 2 * voice] << 8);
  if (!lengths.every((length) => length >= 2 && length % 2 === 0) || 8 + lengths[0] + lengths[1] + lengths[2] > bytes.length) return false;
  // One voice at least ends with the command that stops the piece.
  let at = 8;
  return lengths.some((length) => { at += length; return bytes[at - 2] === 0x01 && bytes[at - 1] === 0x4F; });
};
// A song in the .sidsong format: JSON that says so near its start. The page's program reads it.
const SONG_MAX = 4 << 20;
const isSong = (bytes) => bytes.length > 12 && bytes.length <= SONG_MAX && /^\s*\{[^]*"sidsong"\s*:/.test(String.fromCharCode(...bytes.subarray(0, 400)));
const hasFlags = (bytes) => isSid(bytes) && (bytes[4] << 8 | bytes[5]) >= 2 && bytes.length > HEADER_FLAGS;
const fileNtsc = (bytes) => hasFlags(bytes) && (bytes[HEADER_FLAGS] >> 2 & 3) === 2;
// The file as one for the other machine, for the recording and the analyzer alone: the
// tune that is kept, and exported, stays as it was opened.
function forMachine(bytes, ntsc) {
  if (ntsc === null || ntsc === fileNtsc(bytes) || !hasFlags(bytes)) return bytes;
  const copy = bytes.slice();
  copy[HEADER_FLAGS] = copy[HEADER_FLAGS] & ~0x0C | (ntsc ? 8 : 4);
  return copy;
}
let machine = null;       // true NTSC, false PAL, when the user chose; null for the file's own

let opening = 0;
// start: play it as soon as there is something to play. Only where the visitor has acted on
// the page: a browser gives no sound before that, as after a reload.
// A length the user chose in the Length menu, kept through the next open (another machine,
// or the menu itself); without one a tune opens at its song's length when that is known.
let lengthPicked = null;
const TAIL = 3;   // seconds after a song's known end, to show it stops or loops
// A song's length from the collection's Songlengths.md5 ("m:ss" or "m:ss.SSS", by subsong),
// in whole seconds with the tail; 0 when not known.
function songSeconds(lengths, which) {
  const found = /^(\d+):(\d+(?:\.\d+)?)/.exec(lengths?.[which] || '');
  return found ? Math.ceil(Number(found[1]) * 60 + Number(found[2])) + TAIL : 0;
}
// Sidplayer music says itself where it ends: its length as a collection's list would give it,
// or null for any other file and for a piece that does not end.
function ownLength(bytes) {
  if (!isMus(bytes) || !scope.mus_seconds) return null;
  const at = scope.lab_input(bytes.length);
  if (!at) return null;
  new Uint8Array(scope.memory.buffer, at, bytes.length).set(bytes);
  const seconds = scope.mus_seconds(bytes.length);
  return seconds > 0 ? [Math.floor(seconds / 60) + ':' + (seconds % 60).toFixed(3).padStart(6, '0')] : null;
}
function setLength() {
  const known = songSeconds(tune.lengths, song);
  let option = el.length.querySelector('option[data-song]');
  const wasSong = option?.selected;
  if (known) {
    if (!option) { option = make('option'); option.dataset.song = ''; el.length.prepend(option); }
    option.value = String(known);
    option.textContent = 'Song, ' + Math.floor((known - TAIL) / 60) + ':' + String((known - TAIL) % 60).padStart(2, '0');
    option.title = (isMus(tune.bytes) ? 'To where the piece itself ends' : 'The song\'s length in the collection\'s Songlengths.md5') + ', and ' + TAIL + ' seconds more';
  } else option?.remove();
  const picked = lengthPicked;
  lengthPicked = null;
  if (picked && [...el.length.options].some((choice) => choice.value === picked && (!choice.hasAttribute('data-song') || known))) el.length.value = picked;
  else if (known) el.length.value = String(known);
  else if (wasSong) el.length.value = '180';
}

async function open(bytes, name, wanted, as = null, start = true, lengths = null) {
  const mine = ++opening;
  if (!isSong(bytes) && (bytes.length > 131072 || !(isSid(bytes) || isMus(bytes)))) return say(name + ' is not a .sid tune, a .mus file or a .sidsong song.', true);
  const first = isSid(bytes) ? (bytes[16] << 8 | bytes[17]) - 1 : 0;
  try { await wasm(); } catch (err) { return say('Could not load the lab WebAssembly module: ' + err.message, true); }
  if (mine !== opening) return;
  scope ??= (await WebAssembly.instantiate(module)).exports;
  if (mine !== opening) return;
  // A song is recorded as a .sid file made of it here; its notes and instruments are its own.
  let sid = null;
  // The song's tracks that only the synth plays, by name: this page plays the chips.
  let left = [];
  if (isSong(bytes)) {
    const said = () => new TextDecoder().decode(new Uint8Array(scope.memory.buffer, scope.lab_text(), scope.lab_text_length()).slice());
    const at = scope.song_sid && scope.lab_input(bytes.length);
    if (!at) return say(name + ' is not supported by this version of the lab.', true);
    new Uint8Array(scope.memory.buffer, at, bytes.length).set(bytes);
    if (!scope.song_sid(bytes.length)) return say(name + ': ' + said(), true);
    const { seconds, without } = JSON.parse(said());
    left = without ?? [];
    sid = new Uint8Array(scope.memory.buffer, scope.song_sid_data(), scope.song_sid_length()).slice();
    lengths ??= [Math.floor(seconds / 60) + ':' + (seconds % 60).toFixed(3).padStart(6, '0')];
  }
  pause();
  clearRecording();
  autoplay = start && (navigator.userActivation?.hasBeenActive ?? true);
  // The songs' lengths go with the tune when it is opened again (another song, machine or length).
  tune = { bytes, name, sid, left, lengths: (lengths?.length ? lengths : null) ?? (tune?.bytes === bytes ? tune.lengths : null) ?? ownLength(bytes) };
  machine = as;
  song = wanted ?? Math.max(0, first);
  setLength();
  cursor = 0; loop = null; selected = -1; instrument = -1; following = true;
  mutedBy.forEach((of, chip) => { of.clear(); voicesBy[chip] = 0; mutesBy[chip] = [0, 0]; });
  chipEdits(0); group.clear();
  mutesChanged();
  noEdits();
  view = [0, 10 * CLOCK];
  if (!exporting) exportSay('');
  say('Running the tune.');
  const job = { module, tune: sid ?? forMachine(bytes, machine), song, seconds: Number(el.length.value) };
  worker({ ...job, job: 'trace' }, onTrace);
  worker({ ...job, job: 'notes', sidsong: sid ? bytes : undefined }, onNotes);
  // The song's tracks for the whole synth are rendered once and mixed in by the player.
  synthTracks = null;
  if (node) node.port.postMessage({ type: 'tracks', samples: null });
  if (left.length) worker({ module, job: 'tracks', sidsong: bytes }, (m) => {
    if (m.type === 'failed') { tune.unplayed = m.text; return tell(); }
    if (m.type !== 'tracks') return;
    if (!m.samples) { tune.unplayed = 'they use an instrument this page does not support'; return tell(); }
    synthTracks = { samples: m.samples, rate: m.rate };
    tune.synth = m.tracks;
    if (node) node.port.postMessage({ type: 'tracks', ...synthTracks });
    tell();
  });
  show();
}

// A tune needs six: its recording, its notes, and the states of two recordings on two
// chips. More would be a mistake in this page, and one that starts them without end can
// stop the whole browser, so there is a limit.
const WORKERS = 17;   // and for the states of a second and a third chip, the tune's and the extracted notes'
const PATIENCE = 30000;   // how long one may be silent in the middle of its work, in ms

function worker(first, handler) {
  if (++workersStarted > WORKERS) throw new Error('too many workers for one tune');
  const it = new Worker('lab-worker.js?v=' + VERSION);
  workers.push(it);
  it.heard = performance.now();
  it.busy = first.job !== 'states';
  it.handler = handler;
  it.onmessage = (e) => {
    it.heard = performance.now();
    if (workers.includes(it)) handler(e.data, it);
  };
  it.onerror = (e) => { if (workers.includes(it)) handler({ type: 'failed', text: e.message || 'a worker could not start' }, it); };
  it.postMessage(first);
  return it;
}

// One chip's states are made after the other's: the one that is heard first.
function stateWorker(chip, which = 0) {
  if (takes[which].asked[chip]) return;
  takes[which].asked[chip] = true;
  const it = worker({ module, job: 'states', mos8580: chip, clock: CLOCK }, onStates);
  it.take = which;
  it.chip = chip;
  it.fed = 0;
  feedStates();
}

// The tune's code and the analyzer have limits of their own; this is for what they miss.
setInterval(() => {
  for (const it of [...workers]) {
    if (!it.busy || performance.now() - it.heard < PATIENCE) continue;
    it.terminate();
    workers = workers.filter((other) => other !== it);
    it.handler({ type: 'failed', text: 'it took too long' }, it);
  }
}, 2000);

function feedStates() {
  for (const it of workers) {
    if (it.take === undefined) continue;
    const { writes, writeCount, end } = takes[it.take];
    // In pieces, so that the page hears how far it has come.
    for (let from = it.end ?? -1; from < end; from = it.end) {
      const to = Math.min(end, Math.max(0, from) + CLOCK * 2);
      const until = to === end ? writeCount : after(writeCount, (i) => writes[i * 2], to - 1);
      const part = writes.slice(it.fed * 2, until * 2);
      it.postMessage({ writes: part, end: to }, [part.buffer]);
      it.fed = until;
      it.end = to;
    }
  }
}

function cannotPlay(text) {
  clearRecording();
  tune = null;
  remember(null);
  el.bench.hidden = el.mix.hidden = true;
  el.empty.hidden = false;
  updateButtons();
  say('This tune cannot be played: ' + text, true);
}

// The findings as tiles: the player, each voice, the filter and the volume register, drawn
// from the figures. The sentences are each tile's tooltip; a part with a place in the tune
// goes there when clicked.
// The Chip activity card: found.activity as rows of figures, each drawn against the collection
// in lab-activity.js. [key, label, (unused), text, title].
const ACTIVITY = [
  ['speed', 'Calls per frame', 4, (v) => v.toFixed(v < 10 ? 2 : 0) + 'x', 'How many times per frame the player is called. Self-timed (RSID) tunes have no call rate, so this figure is omitted from their score.'],
  ['writes', 'Writes per second', 9000, (v) => Math.round(v).toLocaleString('en'), 'Register writes per second.'],
  ['peakMs', 'Most in 1 ms', 90, (v) => String(v), 'The most register writes in any millisecond.'],
  ['slots', 'Spread over a frame', 12, (v) => v.toFixed(1) + ' of 32', 'In how many of a frame\'s 32 parts it writes, on average: a sample player writes in all of them.'],
  ['volume', 'Volume changes', 1000, (v) => Math.round(v) + '/s', 'Volume register changes per second: thousands indicate sampled sound.'],
  ['test', 'Test bit set', 30, (v) => Math.round(v) + '/s', 'Times per second a voice\'s test bit is set: thousands indicate sampled sound through the oscillators.'],
  ['flips', 'Waveform within notes', 45, (v) => Math.round(v) + '/s', 'Waveform changes per second while a note sounds.'],
  ['envelope', 'Envelope within notes', 45, (v) => Math.round(v) + '/s', 'Envelope changes per second while a note sounds.'],
  ['gates', 'Gate twice a frame', 16, (v) => v.toFixed(1) + '/s', 'Times per second a voice\'s gate goes both ways in one frame.'],
  ['multiplex', '3+ pitches per frame', 45, (v) => v.toFixed(1) + '/s', 'Times per second a voice plays three or more pitches in one frame.'],
  ['combined', 'Combined waveforms', 0, (v) => (v * 100 < 10 ? (v * 100).toFixed(1) : Math.round(v * 100)) + ' %', 'The share of the voices\' time with more than one waveform on and the gate on. A gated voice is not always heard.'],
  ['ring', 'Ring modulation', 0, (v) => (v * 100 < 10 ? (v * 100).toFixed(1) : Math.round(v * 100)) + ' %', 'The share of the voices\' time with ring modulation and the triangle on and the gate on.'],
  ['sync', 'Hard sync', 0, (v) => (v * 100 < 10 ? (v * 100).toFixed(1) : Math.round(v * 100)) + ' %', 'The share of the voices\' time with hard sync and a waveform on and the gate on.'],
  ['cpu', 'Processor time', 0.5, (v) => Math.round(v * 100) + ' %', 'The share of each call the player\'s code runs, on average.'],
  ['perByte', 'States per byte', 1.4, (v) => v.toFixed(2), 'Distinct register states per frame at each call\'s end, divided by program size in bytes.'],
];
// The collection the figures are measured against (lab-activity.js), once it is loaded. The
// score adds each figure's way from the level one tune in ten passes to the one a tune in a
// hundred reaches, squared and weighed, so a few rare figures count for more than many common
// ones, and folds the sum into 0 to 10.
let STATS = null;
// The card is hidden for now (user, 2026-12-21): nothing is loaded or drawn for it.
const ACTIVITY_CARD = !document.querySelector('.card.activity')?.hidden;
if (ACTIVITY_CARD) import('./lab-activity.js?v=' + VERSION).then((m) => { STATS = m.default; showActivity(); }).catch(() => {});
const SCORED_ = () => STATS.levels;
// Where a value stands in a table of percentiles: the share of tunes below it, 0 to 100.
function percentile(table, value) {
  if (value <= table[0]) return 0;
  let at = 0;
  while (at < 100 && table[at + 1] < value) at++;
  if (at >= 100) return 100;
  const low = table[at], high = table[at + 1];
  return at + (high > low ? (value - low) / (high - low) : 0);
}
function activityScore(values) {
  let sum = 0;
  for (const [key, [common, rare, weight]] of Object.entries(SCORED_())) {
    const value = values[key] || 0;
    if (!(value > common) || (key === 'speed' && values.ownTime)) continue;
    const way = Math.min(1.5, Math.log(value / common) / Math.log(rare / common));
    sum += weight * way * way;
  }
  return 10 * sum / (sum + 4);
}
// The figures in groups, each with its own share of the score; the tune is named by the groups
// that give most of it.
const ACTIVITY_GROUPS = [
  ['Speed', 'fast player', ['speed', 'writes', 'peakMs', 'slots', 'cpu']],
  ['Samples', 'sample player', ['volume', 'test']],
  ['Within notes', 'shaping within notes', ['flips', 'envelope', 'gates', 'multiplex']],
  ['Chip features', 'chip features', ['combined', 'ring', 'sync']],
  ['Code size', 'small program', ['perByte']],
];
function activityParts(values) {
  return ACTIVITY_GROUPS.map(([title, name, keys]) => {
    let sum = 0;
    for (const key of keys) {
      const [common, rare, weight] = SCORED_()[key];
      const value = values[key] || 0;
      if (value > common && !(key === 'speed' && values.ownTime)) sum += weight * Math.min(1.5, Math.log(value / common) / Math.log(rare / common)) ** 2;
    }
    return { title, name, keys, sum };
  });
}
// Small drawings for the card, as SVG text: the values are numbers only.
// Where a value lies on a figure's axis: logarithmic from 0, with the level one tune in ten
// passes about a third of the way and the rest up to three times the rare level, or the value.
function activityAxis(key, value) {
  const [common, rare] = STATS.levels[key];
  const most = Math.max(rare * 3, value);
  const scale = common / 4;
  return (v) => Math.log1p(Math.max(0, v) / scale) / Math.log1p(most / scale);
}
// How the collection's tunes spread over a figure's axis, from its percentiles: bins of tunes.
function spread(table, x, bins) {
  const count = new Array(bins).fill(0);
  for (let i = 0; i < 100; i++) {
    const a = x(table[i]), b = x(table[i + 1]);
    if (b - a < 1 / bins) { count[Math.min(bins - 1, Math.floor(a * bins))] += 1; continue; }
    for (let k = Math.floor(a * bins); k < Math.min(bins, Math.ceil(b * bins)); k++) {
      const over = Math.min(b, (k + 1) / bins) - Math.max(a, k / bins);
      count[k] += over / (b - a);
    }
  }
  return count;
}
function spreadBars(count, width, height, mark, warm) {
  const most = Math.max(...count.map(Math.sqrt), 1e-9);
  const w = width / count.length;
  const shapes = count.map((c, i) => c > 0 ? '<rect x="' + (i * w + 0.5).toFixed(1) + '" y="' + (height - 1 - Math.sqrt(c) / most * (height - 2)).toFixed(1) + '" width="' + Math.max(0.5, w - 1).toFixed(1) + '" height="' + (Math.sqrt(c) / most * (height - 2) + 1).toFixed(1) + '" class="world"/>' : '').join('');
  const at = Math.min(width - 1, Math.max(1, mark * width));
  return '<svg viewBox="0 0 ' + width + ' ' + height + '" preserveAspectRatio="none" class="spread">' + shapes +
    '<line x1="' + at.toFixed(1) + '" x2="' + at.toFixed(1) + '" y1="0" y2="' + height + '" class="' + (warm ? 'tune warm' : 'tune') + '"/></svg>';
}
function radar(parts) {
  const size = 118, c = size / 2, r = 40;
  const point = (i, f) => [c + Math.sin(i / parts.length * 2 * Math.PI) * r * f, c - Math.cos(i / parts.length * 2 * Math.PI) * r * f];
  const ring = (f) => parts.map((_, i) => point(i, f).map((n) => n.toFixed(1)).join(',')).join(' ');
  const shape = parts.map((p, i) => point(i, Math.max(0.03, p.sum / (p.sum + 2))).map((n) => n.toFixed(1)).join(',')).join(' ');
  const labels = parts.map((p, i) => { const [x, y] = point(i, 1.3); return '<text x="' + x.toFixed(1) + '" y="' + (y + 3).toFixed(1) + '" text-anchor="middle">' + p.title + '</text>'; }).join('');
  const spokes = parts.map((_, i) => { const [x, y] = point(i, 1); return '<line x1="' + c + '" y1="' + c + '" x2="' + x.toFixed(1) + '" y2="' + y.toFixed(1) + '"/>'; }).join('');
  return '<svg viewBox="-16 0 ' + (size + 32) + ' ' + size + '" class="radar"><g class="grid"><polygon points="' + ring(1) + '"/><polygon points="' + ring(0.5) + '"/>' + spokes + '</g><polygon points="' + shape + '" class="shape"/>' + labels + '</svg>';
}
// How alike the tune's figures are to each era's: each figure falls in one of the collection's
// bands, and each era has the share of its tunes in that band; those are multiplied over the
// figures, with each era weighed by how many tunes it has. Returns each era's share of the whole,
// summing to 1. Tried on half the collection against the other half, it names the release era
// of 45 % of the tunes and is within one era of 76 %.
function eraLikeness(values) {
  const eras = STATS.eras;
  if (!eras?.bands) return null;
  const logs = eras.names.map((_, e) => {
    let sum = Math.log(eras.tunes[e] || 1);
    for (const [key, { edges, eras: shares }] of Object.entries(eras.bands)) {
      const value = values[key];
      if (!Number.isFinite(value)) continue;
      sum += Math.log(shares[e][edges.filter((edge) => value > edge).length]);
    }
    return sum;
  });
  const most = Math.max(...logs);
  const weights = logs.map((l) => Math.exp(l - most));
  const total = weights.reduce((a, b) => a + b, 0);
  return weights.map((w) => w / total);
}
function eraBars(likeness, released) {
  const names = STATS.eras.names;
  const width = 240, height = 70, bar = width / names.length;
  const best = likeness.indexOf(Math.max(...likeness));
  const year = parseInt((String(released || '').match(/(19|20)\d\d/) || [])[0]);
  const own = names.findIndex((n) => { const [a, b] = n.split('-').map(Number); const last = Math.floor(a / 100) * 100 + b; return year >= a && year <= (last < a ? last + 100 : last); });
  let s = '<svg viewBox="0 0 ' + width + ' ' + (height + 14) + '" class="eras" role="img" aria-label="How alike the tune is to each era">';
  names.forEach((n, e) => {
    const h = Math.max(1, likeness[e] * (height - 4));
    s += '<rect x="' + (e * bar + 2).toFixed(1) + '" y="' + (height - h).toFixed(1) + '" width="' + (bar - 4).toFixed(1) + '" height="' + h.toFixed(1) + '" class="' + (e === best ? 'best' : 'era') + (e === own ? ' own' : '') + '"/>';
    s += '<text x="' + (e * bar + bar / 2).toFixed(1) + '" y="' + (height + 11) + '" text-anchor="middle">' + "'" + n.slice(2, 4) + '</text>';
  });
  return [s + '</svg>', names[best], own >= 0 ? names[own] : null];
}
function showActivity() {
  if (!ACTIVITY_CARD) return;
  const box = $('activity');
  const t = found?.activity;
  if (!t || !STATS) return void box.replaceChildren(make('p', { className: 'muted', textContent: 'Shown once the recording finishes.' }));
  const values = { ...t, perByte: t.data && t.states / Math.max(1, t.speed) >= 500 ? t.states / Math.max(1, t.speed) / t.data : 0 };
  const rare = ACTIVITY.filter(([key]) => values[key] >= SCORED_()[key][1] && !(key === 'speed' && t.ownTime));
  const score = activityScore(values);
  const parts = activityParts(values);
  const total = parts.reduce((a, p) => a + p.sum, 0);
  // Named by the groups that give a quarter of the score or more, the largest first.
  const named = score >= 1 ? parts.filter((p) => p.sum >= total / 4).sort((a, b) => b.sum - a.sum).map((p) => p.name) : [];
  // Named by its largest groups; under a score of 1 by the largest, and not at all with none.
  const leading = named.length ? named : total > 0 ? [parts.reduce((a, b) => (b.sum > a.sum ? b : a)).name] : [];
  const kind = leading.join(', ').replace(/^./, (c) => c.toUpperCase());
  const scoreShare = percentile(STATS.score, score);
  const head = make('div', { className: 'score', title: 'Activity score, 0 to 10, from the figures below, measured against ' + STATS.tunes.toLocaleString('en') + ' tunes: half score below ' + STATS.score[50].toFixed(1) + ', one in ten above ' + STATS.score[90].toFixed(1) + ', one in a hundred above ' + STATS.score[99].toFixed(1) + '.' },
    make('span', { className: 'number' }, make('b', { textContent: score.toFixed(1) }), make('span', { className: 'muted', textContent: '/10' })),
    make('span', { className: 'about' }, make('span', { className: 'kind', textContent: kind }),
      make('span', { className: 'muted', textContent: (scoreShare >= 50 ? 'Top ' + Math.max(1, Math.ceil(100 - scoreShare)) + ' % of ' : 'Measured against ') + STATS.tunes.toLocaleString('en') + ' tunes' })));
  const rows = ACTIVITY.map(([key, label, , text, title]) => {
    if (key === 'speed' && t.ownTime) {
      return make('div', { className: 'stat', title: 'The tune runs its own code in its own time, with no player called at a set rate, so it has no call rate; this figure is left out of its score.' },
        make('span', { className: 'what', textContent: label }), make('span', { className: 'where' }), make('span', { className: 'value', textContent: 'runs on its own' }), make('span', { className: 'fbar spreadbox' }));
    }
    const value = values[key] || 0;
    const level = SCORED_()[key][1];
    const share = percentile(STATS.tables[key], value);
    const x = activityAxis(key, value);
    const drawing = make('span', { className: 'fbar spreadbox' });
    drawing.innerHTML = spreadBars(spread(STATS.tables[key], x, 40), 200, 22, x(value), value >= level);
    title += ' ' + (value > STATS.tables[key][0] ? 'Higher than in ' + Math.floor(share) + ' % of tunes.' : 'As low as in most tunes.');
    const eras = STATS.eras?.share?.[key];
    if (eras) {
      const most = eras.indexOf(Math.max(...eras));
      title += ' Most common in ' + STATS.eras.names[most] + ', where ' + Math.round(eras[most] * 100) + ' % of the tunes pass the level one in ten passes overall.';
    }
    const where = make('span', { className: 'where' + (value >= level ? ' warm' : ''), textContent: share >= 75 ? 'top ' + Math.max(1, Math.ceil(100 - share)) + ' %' : '' });
    return make('div', { className: 'stat', title }, make('span', { className: 'what', textContent: label }), where, make('span', { className: 'value', textContent: text(value) }), drawing);
  });
  const code = make('p', { className: 'fine', textContent: t.data + ' bytes of program; ' + t.states.toLocaleString('en') + ' different states, new ones until ' + clock(t.newUntil * CLOCK) + '.' });
  const byKey = Object.fromEntries(ACTIVITY.map(([key], i) => [key, rows[i]]));
  const groups = parts.map((p) => make('div', { className: 'tile tgroup' },
    make('h3', {}, make('span', { textContent: p.title }), make('span', { className: 'muted', textContent: score >= 1 && p.sum > 0 ? Math.round(100 * p.sum / total) + ' %' : '' })),
    ...p.keys.map((key) => byKey[key])));
  const scoreAxis = (v) => v / 10;
  const world = make('div', { className: 'world', title: 'How the ' + STATS.tunes.toLocaleString('en') + ' tunes of the collection score, and where this one is (the line). Bars are drawn by the square root of their count, so the few high scores show.' });
  world.innerHTML = spreadBars(spread(STATS.score, scoreAxis, 50), 300, 60, scoreAxis(score), score >= STATS.score[99]) + '<div class="axis"><span>0</span><span>5</span><span>10</span></div>';
  const like = eraLikeness(t.ownTime ? { ...values, speed: NaN } : values);
  let eraBox = null;
  if (like) {
    const [svg, best, own] = eraBars(like, about?.released);
    eraBox = make('div', { className: 'erabox', title: 'How closely the tune\'s figures match each era\'s tunes (by release year), weighted by how many tunes each era has. Its own era from the header is outlined. This compares register statistics, not release dates: it matches the release era for about half of tunes, and is within one era for three in four.' });
    const graph = make('div');
    graph.innerHTML = svg;
    eraBox.append(make('span', { className: 'muted', textContent: 'Most like ' + best + (own ? '; released ' + String(about.released).match(/(19|20)\d\d/)[0] : '') }), graph);
  }
  const shape = make('div', { className: 'shapebox', title: 'How much of the score each group gives.' });
  shape.innerHTML = radar(parts);
  const lead = make('div', { className: 'lead' }, head);
  if (rare.length) lead.append(make('span', { className: 'rare', textContent: 'Top 1 %: ' + rare.map(([, label]) => label.toLowerCase()).join(', ') + '.' }));
  const top = make('div', { className: 'techtop' }, lead, world, ...(eraBox ? [eraBox] : []), shape);
  box.replaceChildren(top, make('div', { className: 'tgroups' }, ...groups), code);
}

function showFindings() {
  showActivity();
  const box = $('findings');
  if (!found) return void box.replaceChildren(make('p', { className: 'muted', textContent: 'Shown once the recording finishes.' }));
  const { facts, findings } = found, calls = Math.max(1, facts.calls);
  const caveats = tuneCaveats();
  const share = (part, whole = calls) => whole ? Math.min(100, part / whole * 100) : 0;
  const percent = (value) => value > 0 && value < 1 ? 'under 1 %' : value.toFixed(0) + ' %';
  const said = (test) => findings.filter(test).map((finding) => finding.text).join('\n');
  const go = (node, at) => {
    if (at < 0) return node;
    const act = () => { setFollow(true); jump(at); };
    node.classList.add('go');
    node.tabIndex = 0;
    node.setAttribute('role', 'button');
    node.title = 'Go to ' + clock(at);
    node.addEventListener('click', act);
    node.addEventListener('keydown', (event) => { if (event.key === 'Enter') { event.stopPropagation(); act(); } });
    return node;
  };
  const bar = (percent, color, mark) => {
    const fill = make('i');
    fill.style.width = percent + '%';
    if (color) fill.style.background = color;
    const node = make('span', { className: 'fbar' }, fill);
    if (mark !== undefined) { const most = make('b'); most.style.left = 'calc(' + mark + '% - 1px)'; node.append(most); }
    return node;
  };
  const stat = (label, value, drawing, at = -1) => go(make('div', { className: 'stat' }, make('span', { className: 'what', textContent: label }), make('span', { textContent: value }), drawing || ''), at);
  const chip = (text, at = -1) => go(make('span', { className: 'chip', textContent: text }), at);
  const lamps = (names, lit) => make('div', { className: 'fwaves' }, ...names.map(([name, label], index) => { const node = make('span', { title: label, className: lit(index) ? 'on' : '' }, icon(name)); node.setAttribute('aria-label', label + (lit(index) ? '' : ', not used')); return node; }));
  const tile = (title, color, test, ...parts) => {
    const mark = make('i', { className: 'swatch' });
    if (color) mark.style.background = color;
    return make('div', { className: 'tile', title: said(test) }, make('h3', {}, ...(color ? [mark] : []), title), ...parts);
  };

  // The player.
  const cpu = facts.busy / calls / facts.callCycles * 100, most = facts.busiest / facts.callCycles * 100, full = Math.min(100, Math.max(5, most * 1.15));
  const player = tile('Player', '', (finding) => finding.key.startsWith('player.'),
    facts.ownTime ? stat('Runs', 'in its own time, with no player that is called') : stat('Called', Math.round(facts.rate) + ' times a second' + (facts.perFrame >= 2 ? ', ' + facts.perFrame + ' a frame' : '')),
    facts.ownTime && cpu > 99.5 ? stat('CPU', 'busy all the time', bar(100)) : facts.busy ? stat('CPU', cpu.toFixed(1) + ' %, ' + (most > 100 ? 'longest call ' + (most / 100).toFixed(1) + ' times its turn' : 'at most ' + most.toFixed(1) + ' %'), bar(cpu / full * 100, '', most / full * 100), facts.busiestAt) : '',
    stat('Writes', 'about ' + Math.round(facts.writes / calls) + (facts.ownTime ? ' in a frame' : ' in a call')),
    stat('Idle', share(facts.same, facts.writes).toFixed(0) + ' % change nothing', bar(share(facts.same, facts.writes), 'var(--muted)')),
    facts.firstNote > CLOCK ? stat('First note', clock(facts.firstNote), null, facts.firstNote) : '',
    facts.voiceSamples ? make('div', { className: 'chips' }, chip('voices written at sample rate')) : '');

  // The voices.
  const voices = facts.voices.map((voice, v) => {
    const color = 'var(--v' + (v + 1) + ')', from = [3, 1, 2][v], mine = (finding) => finding.voice === v;
    if (!voice.sounding) return tile('Voice ' + (v + 1), color, mine, make('p', { className: 'big muted', textContent: 'Never sounds' }));
    const used = (bit) => { for (let nibble = 1; nibble < 16; nibble++) if (voice.waves >> nibble & 1 && nibble & bit) return true; return false; };
    const chips = [
      voice.pulseValues > 8 ? chip('pulse sweep, ' + voice.pulseValues + ' widths') : '',
      voice.combined >= 0 ? chip('combined waveforms', voice.combined) : '',
      voice.ring >= 0 ? chip('ring by voice ' + from, voice.ring) : '',
      voice.sync >= 0 ? chip('sync to voice ' + from, voice.sync) : '',
      voice.restarts ? chip((voice.restartBy === 'test' ? 'test bit before ' : 'hard restart, ') + voice.restarts + ' of ' + voice.notes) : '',
    ].filter(Boolean);
    return tile('Voice ' + (v + 1), color, mine,
      lamps([['noise', 'Noise'], ['pulse', 'Pulse'], ['saw', 'Sawtooth'], ['triangle', 'Triangle']], (index) => used(8 >> index)),
      stat('Notes', voice.notes.toLocaleString('en')),
      stat('Sounds', share(voice.sounding).toFixed(0) + ' % of the time', bar(share(voice.sounding), color)),
      chips.length ? make('div', { className: 'chips' }, ...chips) : '');
  });

  // The filter.
  const f = facts.filter, about = (finding) => finding.key.startsWith('filter.');
  const modes = lamps([['low-pass', 'Low-pass'], ['band-pass', 'Band-pass'], ['high-pass', 'High-pass']], (index) => Boolean(f.modes >> index & 1));
  let filter;
  if (!f.heardCalls) {
    const why = findings.find((finding) => finding.key === 'filter.unheard');
    filter = tile('Filter', '', about, make('p', { className: f.set ? 'big warn' : 'big muted', textContent: f.set ? 'Never heard' : 'Not used' }), modes,
      make('p', { className: 'why', textContent: why ? why.text.replace(/^The filter is (never heard|not used): /, '').replace(/^./, (letter) => letter.toUpperCase()) : '' }));
  } else {
    const span = make('i');
    span.style.left = f.cutoffLow / 2047 * 100 + '%';
    span.style.width = Math.max(2, (f.cutoffHigh - f.cutoffLow) / 2047 * 100) + '%';
    filter = tile('Filter', '', about, modes,
      go(stat('Heard', percent(share(f.heardCalls)) + ' of the time', bar(share(f.heardCalls))), f.firstHeard),
      stat('Cutoff', f.cutoffValues > 1 ? f.cutoffLow + ' to ' + f.cutoffHigh + ', ' + f.cutoffValues + ' values' : 'stays at ' + f.cutoffLow, make('span', { className: 'range' }, span)),
      make('div', { className: 'chips' }, ...[0, 1, 2].filter((v) => f.voices >> v & 1).map((v) => chip('voice ' + (v + 1))), f.threeOff >= 0 ? chip('voice 3 cut at times', f.threeOff) : ''));
  }

  // The volume register.
  const volume = facts.volume, steps = Array.from({ length: 16 }, (unused, step) => volume.steps >> step & 1);
  const count = steps.reduce((sum, on) => sum + on, 0);
  const sound = tile('Volume register', '', (finding) => finding.key.startsWith('volume.'),
    make('div', { className: 'steps', title: 'The volume steps the tune uses, 0 to 15' }, ...steps.map((on) => make('i', { className: on ? 'on' : '' }))),
    stat('Steps', count + ' of 16' + (!volume.sampled && count >= 6 ? ', faded' : '')),
    volume.sampled ? stat('Samples', percent(share(volume.sampleCalls)) + ' of the calls, up to ' + volume.mostChanges + ' changes in one', bar(share(volume.sampleCalls), 'var(--warn)'), volume.firstSample) : '');

  box.replaceChildren(...caveats.map((text) => make('p', { className: 'warn', textContent: text })), player, ...voices, filter, sound);
}

function onTrace(m, it) {
  if (m.type === 'failed') return cannotPlay(m.text);
  if (m.type === 'findings') { founds = [m.found, ...(m.found.others || [])]; found = founds[shown] || null; showFindings(); return tell(); }
  if (m.type === 'about') {
    about = m.about;
    CLOCK = about.clock || 985248;
    if (node) node.port.postMessage({ type: 'clock', clock: CLOCK, chips: about.chips });
    if (!chipChosen && about.mos8580 !== Boolean(mos8580)) setChip(about.mos8580 ? 1 : 0);
    stateWorker(mos8580);
    return show();
  }
  const first = takes[0];
  first.writes = appended(first.writes, first.writeCount * 2, m.writes); first.writeCount += m.writes.length / 2;
  first.frames = appended(first.frames, first.frameCount * FRAME_WORDS, m.frames); first.frameCount += m.frames.length / FRAME_WORDS;
  const early = first.end === 0;
  first.end = m.end;
  first.complete = m.progress >= 1;
  addOthers(m.extra);
  look();
  if (complete) {
    it.busy = false;
    if (end < CLOCK / 10 || !first.writeCount) return cannotPlay(m.stopped || 'it writes nothing to the chip');
    const mine = opening;
    setTimeout(() => { if (mine === opening) remember(tune); }, 2000);
  }
  progress.trace = m.progress;
  if (m.extra?.length) takes[0].extra.push(m.extra);
  if (node) node.port.postMessage({ type: 'trace', take: 0, writes: m.writes, extra: m.extra, end, complete });
  if (complete && m.stopped) progress.stopped = m.stopped;
  if (early) { updateButtons(); }
  if (autoplay && end > 0) { autoplay = false; play(); }
  feedStates();
  if (score && complete) { findNoise(); findUses(); showInstruments(); }
  askReplay();
  tell();
  dirty = true;
}

// The notes' worker plays them back once the whole tune is there to compare them with.
const REPLAY_WRITES = 2e6;

function askReplay() {
  const it = workers.find((other) => other.song);
  if (!it || !complete) return;
  it.song = false;
  songWorker = it;
  // The comparison takes the whole recording in one piece, 8 bytes a write (INPUT_MAX in
  // crates/sid-lab/src/lib.rs). A tune past that plays samples, and has no notes to compare.
  if (takes[0].writeCount + takes[0].extra.reduce((sum, part) => sum + part.length / 2, 0) > REPLAY_WRITES) {
    progress.tooLong = true;   // said in the card alone: the status line is long enough for such a tune
    showMatch();
    return tell();
  }
  it.busy = true;
  it.heard = performance.now();
  const original = takes[0].writes.slice(0, takes[0].writeCount * 2), extra = extraOf();
  it.postMessage({ original, extra }, [original.buffer, extra.buffer]);
}

// The other chips' writes of the tune, in one piece.
function extraOf() {
  const parts = takes[0].extra, all = new Uint32Array(parts.reduce((sum, part) => sum + part.length, 0));
  let at = 0;
  for (const part of parts) { all.set(part, at); at += part.length; }
  return all;
}
// The edits as the worker takes them: a line each, the instrument's number, a tab, the line.
const editsText = () => Object.entries(edits).map(([index, { line }]) => index + '\t' + line).join('\n');
// Plays the notes again with the edited instruments, a moment after the last change.
function replayEdits() {
  clearTimeout(replayTimer);
  replayTimer = setTimeout(() => {
    if (!songWorker || !workers.includes(songWorker) || !takes[1] || replaying) return;
    const text = editsText();
    if (text === replayed) return;
    replaying = true;
    songWorker.busy = true;
    songWorker.heard = performance.now();
    const original = takes[0].writes.slice(0, takes[0].writeCount * 2), extra = extraOf();
    songWorker.postMessage({ original, extra, edits: text }, [original.buffer, extra.buffer]);
  }, 500);
}

function onReplay(m) {
  const again = m.edits !== undefined;
  if (again) {
    replaying = false;
    replayed = m.edits;
    // The old take's state workers stop; their places count again.
    const old = (other) => other.take === 1 || other.take >= 4;
    for (const it of workers.filter(old)) it.terminate();
    workers = workers.filter((other) => !old(other));
    workersStarted = workers.length;
    if (node) node.port.postMessage({ type: 'retake', take: 1 });
    m.match.moves = matches[0]?.moves;
    m.match.others.forEach((other, index) => { other.moves = matches[index + 1]?.moves; });
  }
  // The first chip's, and each other chip's apart.
  matches = [m.match, ...(m.match.others || [])];
  match = matches[shown] || null;
  takes[1] = { writes: m.writes, writeCount: m.writes.length / 2, frames: m.frames, frameCount: m.frames.length / FRAME_WORDS, end: takes[0].end, complete: true, points: [new Uint8Array(1 << 14), new Uint8Array(1 << 14)], pointCount: [0, 0], states: [[], []], ready: [0, 0], asked: [false, false], extra: m.extra?.length ? [m.extra] : [] };
  takes.length = 4;   // the other chips' are made anew
  addOthers(m.extra, 1);
  if (node) node.port.postMessage({ type: 'trace', take: 1, writes: m.writes, extra: m.extra, end: takes[1].end, complete: true, renew: again });
  stateWorker(mos8580, 1);
  if (take && shown) stateWorker(mos8580, viewed());
  look();
  showMatch();
  updateButtons();
  showNote();   // the instrument's moves are known now
  overviewDirty = true;
  dirty = true;
  el.take1.title = replayed ? 'The analyzer\'s notes, played back with your changed instruments' : 'The analyzer\'s notes and instruments, played back on the same voices';
  // Edits restored before the first replay, or made while this one ran.
  replayEdits();
}

function showMatch() {
  el.matchNote.hidden = Boolean(match);
  el.matchNote.textContent = progress.tooLong ? 'Too many register writes to compare.' : progress.noNotes || progress.noReplay ? 'There is nothing to compare.' : 'Compared when the notes are found.';
  if (!match) return el.match.replaceChildren();
  const share = (value) => value === null ? null : (value * 100).toFixed(value > 0.9995 || value < 0.1 ? 0 : 1) + ' %';
  const off = (value) => 'off ' + (value * 100).toFixed(1) + ' %';
  el.match.replaceChildren(...[
    ['Notes played', match.played + ' of ' + match.notes, 'Notes that have a MIDI number and an instrument. The others are left out.'],
    ['Gate', share(match.gate), 'How often both have the note on, or both off.'],
    ['Waveform', share(match.waveform), 'While both hold a note: the same waveforms.'],
    ['Ring and sync', share(match.ring), 'While both hold a note: the same two switches.'],
    ['Pitch', share(match.pitch), 'While both hold a pitched note: within 50 cents. Half of the time the difference is below ' + match.cents.toFixed(1) + ' cents.'],
    ['After the note', share(match.after), 'In the first eight fiftieths of a second after the tune ends a note, while neither has one on: the same waveforms and switches.'],
    ['Pulse width', off(match.pulse), 'The average difference, as a share of the whole range.'],
    ['Filter routing', share(match.routing), 'The same voices go through the filter.'],
    ['Filter mode', share(match.mode), 'While both use the filter: the same outputs.'],
    ['Cutoff', match.mode === null ? null : off(match.cutoff), 'While both use the filter: the average difference, as a share of the whole range.'],
  ].filter(([, value]) => value !== null).map(([name, value, title]) => make('div', { title }, make('dt', { textContent: name }), make('dd', { textContent: value }))));
}

function onNotes(m, it) {
  if (m.type === 'grain') return onGrainNote(m);
  if (m.type !== 'progress') it.busy = false;
  if (m.type === 'failed' && replaying) {
    replaying = false;
    return say('The changed instruments could not be played in the song: ' + m.text, true);
  }
  if (m.type === 'replay') return onReplay(m);
  if (m.type === 'failed' && score) { progress.noReplay = m.text; showMatch(); return tell(); }
  if (m.type === 'progress') progress.notes = m.progress;
  else if (m.type === 'failed') { progress.notes = 1; progress.noNotes = m.text; showMatch(); }
  else if (m.type === 'instruments') {
    instrumentsMade = m.instruments;
    soundsMade = m.instruments.patches.slice();
    keyboard?.instruments(m.instruments);
    keysChoose();
    restoreEdits();
    return;
  }
  else if (m.type === 'notes') {
    scores = Array.from({ length: about?.chips || 1 }, (unused, chip) => scoreOf(m.song, chip));
    meter = null;
    if (about && (about.busy || 0) !== m.song.busy) { about.busy = m.song.busy; show(); showFindings(); }
    score = scores[shown];
    recallChosen();
    progress.notes = 1;
    mutesChanged();
    shiftsChanged();
    findNoise();
    showInstruments();
    showNote();
    updateButtons();
    it.song = true;
    askReplay();
  }
  tell();
  dirty = true;
}

function onStates(m, it) {
  if (m.type === 'sizes') { stateSize = m.size; interval = m.interval; point = m.point; return; }
  if (m.type === 'failed') { progress.states = m.text; return tell(); }
  const chip = it.chip, { states, points, pointCount, ready, end, complete } = takes[it.take];
  if (m.blobs.length) {
    states[chip].push(m.blobs);
    // Another chip's go with the tune's own recording, as that chip's.
    if (node) node.port.postMessage(it.take < 2 ? { type: 'states', take: it.take, mos8580: chip, blobs: m.blobs, size: stateSize } : { type: 'states', ...otherOf(it.take), mos8580: chip, blobs: m.blobs, size: stateSize });
  }
  points[chip] = appended(points[chip], pointCount[chip] * POINT_BYTES, m.points);
  pointCount[chip] += m.points.length / POINT_BYTES;
  ready[chip] = pointCount[chip] * point;
  if (complete && ready[chip] > end - 2 * point) {
    it.terminate();
    workers = workers.filter((other) => other !== it);
    stateWorker(1 - chip, it.take);
  }
  overviewDirty = true;
  tell();
  dirty = true;
}

// A noise note has a frequency, so it has a MIDI number, but nobody hears that pitch.
function findNoise() {
  noise = score.notes.map((note) => {
    let calls = 0, noisy = 0;
    const last = Math.min(frameCount - 1, frameAt(note[END] - 1));
    for (let f = frameAt(note[START]); f <= last; f++) {
      calls++;
      if ((left(f, note[VOICE] * 7 + 4) & 0xF0) === 0x80) noisy++;
    }
    return noisy * 2 > calls;
  });
}

// ---- sound ----

const wideGain = () => $('wide').value / 100 * 0.8;
let wide = null;
let context = null, node = null, gain = null, analyser = null, spectrum = null, starting = null;
let playing = false;
let autoplay = false;   // the tune being opened plays when its recording begins
let heard = { cycle: 0, time: 0 };
let cursor = 0;
let loop = null;
let chipChosen = false;

function audio() {
  starting ??= (async () => {
    context = new AudioContext({ latencyHint: 'playback' });
    await Promise.all([wasm(), context.audioWorklet.addModule('lab-worklet.js?v=' + VERSION)]);
    const made = new AudioWorkletNode(context, 'sid-lab', { numberOfInputs: 0, outputChannelCount: [2] });
    gain = context.createGain();
    gain.gain.value = el.volume.value / 100;
    analyser = context.createAnalyser();   // before the volume slider; passes the sound on as it is
    made.connect(analyser).connect(gain);
    // Wide: the chip has one output. The left side gets it plus a little of itself 13 ms late and
    // without its bass, the right side gets it minus the same, so the two together are still
    // the chip's own sound. At no width both sides are that alone.
    const sides = context.createChannelMerger(2), late = context.createDelay(0.05), high = context.createBiquadFilter(), other = context.createGain();
    late.delayTime.value = 0.013;
    high.type = 'highpass'; high.frequency.value = 250;
    wide = context.createGain();
    wide.gain.value = wideGain();
    other.gain.value = -1;
    for (const part of [gain, high, late, wide, other]) { part.channelCount = 1; part.channelCountMode = 'explicit'; }
    gain.connect(sides, 0, 0); gain.connect(sides, 0, 1);
    gain.connect(high).connect(late).connect(wide);
    wide.connect(sides, 0, 0); wide.connect(other).connect(sides, 0, 1);
    sides.connect(context.destination);
    // For the spectrum: finer than the waveform needs, and each look on its own.
    spectrum = context.createAnalyser();
    spectrum.fftSize = 4096;
    spectrum.smoothingTimeConstant = 0.5;
    spectrum.minDecibels = -90; spectrum.maxDecibels = -15;
    made.connect(spectrum);
    await new Promise((resolve, reject) => {
      made.port.onmessage = (e) => e.data.type === 'ready' ? resolve() : reject(new Error(e.data.text));
      made.port.postMessage({ type: 'wasm', bytes: moduleBytes });
    });
    made.port.onmessage = (e) => onSound(e.data);
    node = made;
    sendRecording();
  })();
  starting.catch(() => { starting = null; });
  return starting;
}

function sendRecording() {
  node.port.postMessage({ type: 'reset', mos8580 });
  node.port.postMessage({ type: 'clock', clock: CLOCK, chips: about?.chips || 1 });
  takes.slice(0, 2).forEach((it, take) => {
    node.port.postMessage({ type: 'trace', take, writes: it.writes.slice(0, it.writeCount * 2), end: it.end, complete: it.complete });
    for (const extra of it.extra || []) node.port.postMessage({ type: 'trace', take, writes: [], extra, end: it.end, complete: it.complete });
    it.states.forEach((list, chip) => list.forEach((blobs) => node.port.postMessage({ type: 'states', take, mos8580: chip, blobs, size: stateSize })));
  });
  takes.forEach((it, index) => { if (index >= 2) it.states.forEach((list, chip) => list.forEach((blobs) => node.port.postMessage({ type: 'states', ...otherOf(index), mos8580: chip, blobs, size: stateSize }))); });
  if (synthTracks) node.port.postMessage({ type: 'tracks', ...synthTracks });
  node.port.postMessage({ type: 'loop', loop });
  node.port.postMessage({ type: 'mutes', mutes, take, chip: shown });
  node.port.postMessage({ type: 'edits', edits: editsOf() });
  node.port.postMessage({ type: 'shifts', shifts, chip: shown });
  sendChipEdits(false);
  node.port.postMessage({ type: 'speed', speed });
}

// ---- muting ----

// The chip can only leave out a voice, so an instrument is muted by leaving out the voice
// it plays on from the start of each of its notes to the start of that voice's next one:
// its release is silent too. What it does to the filter and the volume stays.
// Each chip of a tune for several has its own mutes, held registers and transpositions:
// these are the shown chip's, and 'chipEdits' brings another chip's here.
const mutedBy = [new Set(), new Set(), new Set()], voicesBy = [0, 0, 0], mutesBy = [[0, 0], [0, 0], [0, 0]];
let muted = mutedBy[0];       // instruments, and -1 for what belongs to none
let mutedVoices = 0;          // voices, a bit each
let mutes = [0, 0];           // what that comes to: [cycle, voices left out from there, ...]

// The extracted notes are played on a fixed grid of frames, the same for every chip.
const startOf = (note) => take ? Math.floor(note[START] / matches[0].frame) * matches[0].frame + matches[0].shift : note[START];
function mutesFor(chip) {
  const muted = mutedBy[chip], voices = chip === shown ? mutedVoices : voicesBy[chip];
  let bits = muted.has(-1) ? 7 : voices;
  const mutes = [0, bits];
  const asGrains = chip === shown ? grainsSongOf : -1, also = (patch) => asGrains >= 0 && Boolean(grainsAlso.get(patch)?.note);
  if (scores[chip] && (muted.size || asGrains >= 0)) {
    for (const note of scores[chip].notes) {
      const bit = 1 << note[VOICE], next = voices & bit || muted.has(note[PATCH]) || note[PATCH] === asGrains || also(note[PATCH]) ? bits | bit : bits & ~bit;
      if (next === bits) continue;
      bits = next;
      const start = startOf(note);
      if (mutes[mutes.length - 2] === start) mutes[mutes.length - 1] = bits; else mutes.push(start, bits);
    }
  }
  return mutes;
}
function mutesChanged() {
  if (muted.size === 1) muted.delete(-1);   // every instrument is back on
  voicesBy[shown] = mutedVoices;
  mutes = mutesBy[shown] = mutesFor(shown);
  if (node) node.port.postMessage({ type: 'mutes', mutes, take, chip: shown });
  showMutes();
}
function showMutes() {
  for (const button of document.querySelectorAll('button.mute')) {
    const on = button.voice === undefined ? muted.has(button.patch) : Boolean(mutedVoices >> button.voice & 1);
    button.setAttribute('aria-pressed', String(on));
    if (button.voice === undefined) button.parentNode.classList.toggle('muted', on);
  }
  el.muteBar.hidden = !score || !score.patches.length;
  el.muteAll.disabled = Boolean(score) && score.patches.every((patch, index) => muted.has(index));
  el.unmute.disabled = !muted.size && !mutedVoices;
  dirty = true;
}
function muteInstrument(index) {
  if (!muted.delete(index)) muted.add(index);
  mutesChanged();
}
const mutedAt = (cycle) => mutes[after(mutes.length / 2, (index) => mutes[index * 2], cycle) * 2 - 1];
el.muteAll.addEventListener('click', () => { muted.add(-1); score.patches.forEach((patch, index) => muted.add(index)); mutesChanged(); });
el.unmute.addEventListener('click', () => { muted.clear(); mutedVoices = 0; mutesChanged(); });
// Every chip's mutes and transpositions again, for the audio thread: the extracted notes
// start elsewhere than the tune's, and a worklet made anew knows none.
function sendChipEdits(all) {
  for (let chip = 0; chip < (about?.chips || 1); chip++) {
    if (!all && chip === shown) continue;
    mutesBy[chip] = mutesFor(chip); shiftsBy[chip] = shiftsFor(chip);
    if (node) { node.port.postMessage({ type: 'mutes', mutes: mutesBy[chip], take, chip }); node.port.postMessage({ type: 'shifts', shifts: shiftsBy[chip], chip }); }
  }
}

// ---- changes to what is played ----

// Kept apart from the recording: the timeline, the notes and the export stay the tune's own.
// A hold replaces bits of a register in every write the chip gets, the pitch changes the
// voices' frequencies, the speed how fast the writes come. The audio thread applies them
// (lab-worklet.js); here they are applied to what the registers and the waveforms show.
const holdsBy = [new Map(), new Map(), new Map()], transposesBy = [new Map(), new Map(), new Map()], shiftsBy = [[0, 1, 1, 1], [0, 1, 1, 1], [0, 1, 1, 1]];
let holds = holdsBy[0];       // a key and what it holds: [[register, mask, bits], ...]
// Those of the filter: its cutoff, its resonance, and the switches of $D417 and $D418 but the volume.
const FILTER_HOLDS = ['cutoff', 'high23', ...[1, 2, 4, 8].map((bit) => 'bit23.' + bit), ...[16, 32, 64, 128].map((bit) => 'bit24.' + bit)];
let speed = 1, pitch = 0;     // the pitch in semitones
// An instrument played higher or lower, in semitones: the voice it plays on has its frequency
// changed from the start of each of its notes to the start of that voice's next one, as a
// muted instrument's voice is left out.
let transposes = transposesBy[0];
let shifts = [0, 1, 1, 1];    // what that comes to: [cycle, ratio of voice 1, 2, 3, ...]
const changed = () => holds.size > 0 || pitch !== 0 || shifts.length > 4;
const byAt = (cycle) => { const i = Math.max(0, after(shifts.length / 4, (k) => shifts[k * 4], cycle) - 1) * 4; return [shifts[i + 1], shifts[i + 2], shifts[i + 3]]; };
function shiftsFor(chip) {
  const transposes = transposesBy[chip], shifts = [0, 1, 1, 1];
  if (scores[chip] && transposes.size) {
    const by = [1, 1, 1];
    for (const note of scores[chip].notes) {
      const ratio = 2 ** ((transposes.get(note[PATCH]) || 0) / 12);
      if (by[note[VOICE]] === ratio) continue;
      by[note[VOICE]] = ratio;
      const start = startOf(note);
      if (shifts[shifts.length - 4] === start) shifts.splice(shifts.length - 3, 3, ...by); else shifts.push(start, ...by);
    }
  }
  return shifts;
}
function shiftsChanged() {
  keysChoose();
  shifts = shiftsBy[shown] = shiftsFor(shown);
  if (node) node.port.postMessage({ type: 'shifts', shifts, chip: shown });
  if (score) score.range = null;   // the timeline makes room for where the notes are now
  for (const it of rows) it.last = -1;
  showEdits();
  dirty = true;
}
// Instruments selected together, by a box drawn in the timeline or Ctrl-clicks in the list:
// the buttons above the list transpose them as one.
const group = new Set();
let boxTool = false, boxing = null;   // the box being drawn: [x0, y0, x1, y1] in the timeline
function showGroup() {
  el.groupBar.hidden = !group.size || !score;
  el.groupText.textContent = plural(group.size, 'instrument') + ' selected';
  items.forEach((item, index) => item.classList.toggle('picked', group.has(index)));
  grainAlsoSync();
  dirty = true;
}
function transposeGroup(by) {
  for (const index of group) {
    const to = Math.max(-24, Math.min(24, (transposes.get(index) || 0) + by));
    if (to) transposes.set(index, to); else transposes.delete(index);
  }
  shiftsChanged();
  showInstruments();
}
el.groupDown12.addEventListener('click', () => transposeGroup(-12));
el.groupDown.addEventListener('click', () => transposeGroup(-1));
el.groupUp.addEventListener('click', () => transposeGroup(1));
el.groupUp12.addEventListener('click', () => transposeGroup(12));
el.groupOff.addEventListener('click', () => { group.clear(); showGroup(); });
el.boxTool.addEventListener('click', () => { boxTool = !boxTool; el.boxTool.setAttribute('aria-pressed', String(boxTool)); el.lanes.style.cursor = boxTool ? 'crosshair' : ''; });
function transpose(index, semitones) {
  if (semitones) transposes.set(index, semitones); else transposes.delete(index);
  shiftsChanged();
}
function editOf(held = holds) {
  const keep = new Uint8Array(25).fill(255), set = new Uint8Array(25);
  for (const parts of held.values()) for (const [register, mask, bits] of parts) { keep[register] &= ~mask; set[register] = set[register] & ~mask | bits; }
  return { keep, set, ratio: 2 ** (pitch / 12) };
}
let edit = editOf();
// Every chip's, for the audio thread: the pitch is one for all, the held registers each chip's.
const editsOf = () => holdsBy.map((held) => editOf(held));
// Brings a chip's mutes, held registers and transpositions to where the page reads them.
function chipEdits(chip) {
  muted = mutedBy[chip]; mutedVoices = voicesBy[chip]; mutes = mutesBy[chip];
  holds = holdsBy[chip]; transposes = transposesBy[chip]; shifts = shiftsBy[chip];
  edit = editOf();
}

// The registers as the chip has them, from what the tune wrote.
const heardRegisters = (registers, cycle = position()) => { if (!changed()) return registers; const by = byAt(cycle); return registers.map((value, register) => edited(registers, register, edit, by)); };

function showEdits() {
  el.speed.value = String(speed);
  el.pitch.value = String(pitch);
  el.editsOff.hidden = !holdsBy.some((of) => of.size) && !pitch && speed === 1 && !transposesBy.some((of) => of.size);   // it undoes every chip's
  el.filterFree.hidden = !FILTER_HOLDS.some((key) => holds.has(key));
}
function editsChanged() {
  edit = editOf();
  keyboard?.edit(edit);
  keysChoose();
  if (node) node.port.postMessage({ type: 'edits', edits: editsOf() });
  for (const it of rows) it.last = -1;
  showEdits();
  dirty = true;
}
function setSpeed(value) {
  if (playing && context) heard = { cycle: position(), time: audioTime() - outputDelay() };
  speed = value;
  if (node) node.port.postMessage({ type: 'speed', speed });
  showEdits();
}
function noEdits() {
  for (const held of holdsBy) held.clear();
  pitch = 0;
  if (transposesBy.some((of) => of.size)) {
    transposesBy.forEach((of, chip) => { of.clear(); shiftsBy[chip] = [0, 1, 1, 1]; if (node && chip !== shown) node.port.postMessage({ type: 'shifts', shifts: shiftsBy[chip], chip }); });
    shiftsChanged();
    if (score) showInstruments();
  }
  for (const it of rows) { if (it.release) it.release(true); it.forget?.(); }
  editsChanged();
  setSpeed(1);
}

function onSound(m) {
  if (m.type === 'grains' || m.type === 'grains-at') onGrains(m);
  else if (m.type === 'at') heard = { cycle: m.cycle, time: m.time };
  else if (m.type === 'started') { progress.approximate = !m.exact; tell(); }
  else if (m.type === 'ended') { pause(); cursor = end; dirty = true; }
  else if (m.type === 'stopped') { grainsStop(); pause(); say('The sound stopped: ' + m.text + '. Reload the page to start it again.', true); }
}

async function play() {
  if (playing || !end) return;
  // The grains play in place of the tune: one or the other. Unless the tune's notes play them.
  if ((grains || grainsMaking) && grainsSongOf < 0) grainsStop();
  if (cursor >= end - CLOCK / 50 && complete) cursor = loop ? loop[0] : 0;
  const fresh = !node;
  playing = true;
  updateButtons();
  try { await audio(); await context.resume(); } catch (err) {
    playing = false;
    updateButtons();
    return say('The sound could not start: ' + err.message, true);
  }
  if (!playing) return;
  if (!fresh && node.recording !== opening) sendRecording();
  node.recording = opening;
  heard = { cycle: cursor, time: context.currentTime };
  node.port.postMessage({ type: 'play', at: cursor });
  dirty = true;
}

function pause() {
  if (!playing) return;
  cursor = position();
  playing = false;
  if (node) node.port.postMessage({ type: 'pause' });
  updateButtons();
  dirty = true;
}

// ---- grains: the tune as grains at the position (crates/sid-lab/src/grains.rs, over
// `undead-sid`'s granular engine). The worklet plays them in place of the tune. ----
// The presets are that engine's plan's: starting points, not measured choices.
const GRAIN_ROWS = [
  // key, label, lowest, highest, step, what a value reads as, a title
  ['length', 'Length', 20, 800, 5, (v) => v + ' ms', 'How long a grain sounds'],
  ['density', 'Density', 1, 48, 1, (v) => v + ' /s', 'Grains started per second'],
  ['scatter', 'Scatter', 0, 1000, 5, (v) => v + ' ms', 'A grain starts within this much either side of the position'],
  ['attack', 'Attack', 1, 99, 1, (v) => v + ' %, ' + Math.round(v / 100 * grainLength()) + ' ms', 'The share of a grain its window rises for; the rest it falls. 50: even. Low: each grain cuts in, and a short sound is heard from its start'],
  ['pitch', 'Pitch', -24, 24, 1, (v) => (v > 0 ? '+' : '') + v + ' st', 'Every grain\'s pitch, in semitones'],
  ['detune', 'Detune', 0, 700, 1, (v) => v + ' ct', 'Each grain\'s own pitch, within this many cents either way'],
  ['filter', 'Filter', [['set', 'Shared, set here'], ['tune', 'Shared, as the tune\'s'], ['own', 'Each grain\'s own']], 0, 0, null, 'Shared: the grains\' voices go past their own filters and meet in one filter of the chip\'s kind, so that they distort against each other as the voices of one chip do. As the tune\'s: its cutoff, resonance and kind are the tune\'s at the position; where the tune uses no filter, nothing is filtered. Each grain\'s own: every grain filters as the tune did where it was cut.'],
  ['cutoff', 'Cutoff shift', -24, 24, 1, (v) => (v > 0 ? '+' : '') + v + ' st', 'The filter\'s cutoff, moved in semitones'],
  ['scan', 'Scan', 0, 100, 1, (v) => v + ' %', 'How fast the position moves through the tune when not frozen, against the tune\'s own speed'],
  ['pressTo', 'Pressure', [['level', 'Level of the note'], ['cutoff', 'Opens the filter'], ['off', 'Nothing']], 0, 0, null, 'What a MIDI key\'s pressure does. Level: each note louder under its finger. Opens the filter: the hardest pressed finger opens the shared filter from the cutoff set above towards fully open; with the filter "Shared, set here".'],
  ['slideTo', 'Slide', [['place', 'Place of the grains'], ['cutoff', 'Filter cutoff'], ['resonance', 'Filter resonance'], ['off', 'Nothing']], 0, 0, null, 'What a finger\'s slide along its key does on an MPE keyboard. Place: that note\'s grains are taken from elsewhere. Filter cutoff or resonance: the shared filter\'s, set by the finger that is furthest along, in place of the one set above while a finger is down; with the filter "Shared, set here".'],
  ['reach', 'Slide reach', 0, 10, 0.1, (v) => v.toFixed(1) + ' s', 'On an MPE keyboard, how far a finger\'s slide along its key moves that note\'s grains from the position, either way'],
  ['place', 'Place', 0, 100, 1, (v) => v + ' %', 'With an instrument chosen: where in its note the grains are taken from when frozen, from its start to its end'],
];
const GRAIN_PRESETS = {
  'Amber haze': { frozen: false, length: 360, density: 24, scatter: 240, pitch: 0, detune: 24, cutoff: 0 },
  'Frozen glass': { frozen: true, length: 520, density: 26, scatter: 65, pitch: 12, detune: 9, cutoff: 7 },
  'Bit rain': { frozen: false, length: 65, density: 38, scatter: 1000, pitch: 7, detune: 700, cutoff: 10 },
  'Low orbit': { frozen: false, length: 590, density: 18, scatter: 400, pitch: -12, detune: 14, cutoff: -9 },
  'Single grain': { frozen: true, length: 240, density: 2, scatter: 0, pitch: 0, detune: 0, cutoff: 0 },
};
const grainSet = { frozen: true, attack: 30, length: 360, density: 24, scatter: 120, pitch: 0, detune: 12, cutoff: 0, scan: 25, place: 15, reach: 2, pressTo: 'cutoff', slideTo: 'place', filter: 'set', kind: 0x10, filterCutoff: 1024, resonance: 8 };
// What the grains are of, or would be if they were started now: an instrument's number, or -1.
const grainsWould = () => (songWorker && workers.includes(songWorker) ? instrument : -1);
const grainSource = () => (grains || grainsMaking ? grainsOf : grainsWould());
// Why a row has no effect as things stand, for the rows that can be so: such a row is shown
// off, with the reason, so that no slider moves without being heard.
const GRAIN_OFF = {
  shared: () => (grainSet.filter !== 'set' ? 'Used with the filter "Shared, set here"' : ''),
  cutoff: () => (grainSet.filter === 'set' ? 'The shared filter is set here: its cutoff is the one above' : ''),
  scan: () => (grainSet.frozen ? 'Frozen: the position stands still' : ''),
  reach: () => (grainSet.slideTo !== 'place' ? 'Used when the slide moves the place of the grains' : grainSource() >= 0 ? 'Over an instrument a finger\'s slide covers its whole note, from its start to its end' : ''),
  place: () => (grainSource() < 0 ? 'For an instrument chosen in the list; the grains of the tune are taken at the timeline\'s position' : ''),
};
// What the grains that sound are of: an instrument's number (its one note alone, { end } in
// cycles), or -1 for the tune. They are of the instrument chosen in the list, as the Keyboard
// card plays that one; with none chosen, of the tune at the position.
let grainsOf = -1, grainNote = null;
// Place is a share of the note's sound, not of its recording, which runs on while it dies away.
// And of the part of it a grain can start in and still end inside the sound: placed at the
// sound's end, a grain played what comes after it, which is nothing (the user, 2026-12-27:
// on a 1080 ms bass the far end of a pad's slide was near silent). The scatter either side
// is kept inside too, and is no wider than fits.
const grainSpan = () => Math.max(0, grainNote.sound - grainLength() * CLOCK / 1000);
const grainScatter = () => (grainNote ? Math.min(grainSet.scatter, grainSpan() / CLOCK * 1000 / 2) : grainSet.scatter);
const grainAt = (share) => { const edge = grainScatter() * CLOCK / 1000; return edge + (grainSpan() - 2 * edge) * share; };
const grainPlace = () => grainAt(grainSet.place / 100);
// An instrument's sound with no stretch to scan (no longer than a grain): the position stands
// at Place whatever Frozen says.
const grainStill = () => Boolean(grainNote) && grainAt(1) - grainAt(0) <= CLOCK / 100;
// Where a held note's grains are taken from, in cycles from the position, by its finger's slide.
const grainSlideCycles = (value) => (grainNote ? grainAt(value) - (grainSet.frozen ? grainPlace() : 0) : (value - 0.5) * 2 * grainSet.reach * CLOCK);
// A grain's length as it is played. Over an instrument no longer than the note's sound: a
// drum of 40 ms under a 360 ms grain is all under the rise of the grain's window, and was
// not heard at all (the user, 2026-12-27; measured after, 0.017 against 0.31 at 40 ms).
const grainLength = () => (grainNote ? Math.min(grainSet.length, Math.max(20, grainNote.sound / CLOCK * 1000)) : grainSet.length);
let grains = false, grainsMaking = false, grainsMs = 0, grainsKeys = true;
// From the song: the tune plays on, without the instrument the grains are of, and its notes
// of that instrument start the grains (the user, 2027-01-02). Only over an instrument.
let grainsSong = false;
// Tells the player whether the tune's notes play the grains, and with which notes: the
// instrument's on the chip shown, as the take that plays has them, each at its pitch with
// the instrument's transposition, a note without a pitch at the recording's own. The
// instrument's voice is left out of the tune for as long.
function grainSongSend() {
  const of = grains && grainsSong && grainNote && grainsOf >= 0 && score ? grainsOf : -1;
  if (of < 0 && grainsSongOf < 0) return;
  grainsSongOf = of;
  if (node && grains) {
    node.port.postMessage({ type: 'grains-song', notes: of >= 0 ? grainSongNotes(of, grainNote.root) : null });
    node.port.postMessage({ type: 'grains-gated', on: grainsKeys || of >= 0 });
  }
  grainAlsoSync();
  grainSongMutes();
}
function grainSongNotes(of, root) {
  const mine = score.notes.filter((note) => note[PATCH] === of).map((note) => [startOf(note), note[END], note]).sort((a, b) => a[0] - b[0]);
  const notes = new Float64Array(mine.length * 4);
  mine.forEach(([start, to, note], i) => {
    const key = note[ROOT] < 0 ? root ?? 60 : Math.max(0, Math.min(127, note[ROOT] + (transposes.get(of) || 0)));
    notes.set([start, Math.max(to, start + 1), key * 100 + (note[ROOT] < 0 ? 0 : note[CENTS] || 0), key], i * 4);
  });
  return notes;
}
// The voices of the instruments that play as grains out of the tune, or back in it.
function grainSongMutes() {
  mutes = mutesBy[shown] = mutesFor(shown);
  if (node) node.port.postMessage({ type: 'mutes', mutes, take, chip: shown });
}
// The card's settings and place as they come out for another instrument's note: a grain is
// no longer than that note's sound, and Place is a share of it.
function grainOf(note, what) {
  const mine = grainNote, sent = grainFilterSent;
  grainNote = note;
  try { return what(); } finally { grainNote = mine; grainFilterSent = sent; }
}
// The instruments picked in the list play as grains too while the tune's notes play the
// grains (the user, 2027-01-02): GRAINS_ALSO_MOST of them beside the card's own, each an
// engine of its own on the audio thread, with the card's settings. The worker that has the
// song makes each one's note; it plays when the player has it (onGrainAlso, 'grains-also').
function grainAlsoSync() {
  if (grainsSongOf < 0 && !grainsAlso.size) return;
  const wanted = grainsSongOf >= 0 && score && songWorker && workers.includes(songWorker) ? [...group].filter((index) => index !== grainsSongOf && score.patches[index]?.count).slice(0, GRAINS_ALSO_MOST) : [];
  let changed = false;
  for (const index of [...grainsAlso.keys()]) {
    if (wanted.includes(index)) continue;
    changed ||= Boolean(grainsAlso.get(index).note);
    grainsAlso.delete(index);
    if (node && grains) node.port.postMessage({ type: 'grains-also', id: index, on: false });
  }
  for (const index of wanted) {
    if (grainsAlso.has(index)) continue;
    grainsAlso.set(index, { note: null });
    songWorker.postMessage({ job: 'grain', patch: index, mos8580, run: grainsRun, also: true });
  }
  if (changed) grainSongMutes();
}
function onGrainAlso(m) {
  const it = grainsAlso.get(m.patch);
  if (!it || m.run !== grainsRun || grainsSongOf < 0 || !grains) return;
  if (m.error) { grainsAlso.delete(m.patch); return; }
  it.note = { end: m.end, sound: m.sound || m.end, place: grainSet.place, root: m.root };
  node.port.postMessage({ type: 'grains-also', on: true, id: m.patch, writes: m.writes, end: m.end, root: m.root, at: grainOf(it.note, grainPlace), settings: grainOf(it.note, grainSettings), notes: grainSongNotes(m.patch, m.root) }, [m.writes.buffer]);
  grainSongMutes();
  showGrains();
}
// Each start has a number, and the player's answers carry it: a start, a stop and another
// start can follow each other faster than the player answers, and an answer to an earlier
// start is not about the grains asked for now.
let grainsRun = 0;
grainsClear = () => { if (grains || grainsMaking) grainsStop(); };
// The Keyboard card's notes, when the grains take them (lab-keys.js, 'grab').
// 'level' and 'cents' are the note's own touch from a MIDI keyboard: how hard it was struck and
// is pressed, and its pitch with its bend.
function grainKey(note, on, level = 1, cents = note * 100, pressure = -1) {
  if (note < 0) { grainSlides.clear(); grainPresses.clear(); grainTouches.clear(); } else if (!on) { grainSlides.delete(note); grainPresses.delete(note); grainTouches.delete(note); }
  if (!grains || !grainsKeys) return false;
  if (on) grainTouch(note, level, cents, pressure, true);
  node.port.postMessage({ type: 'grains-note', note, on, level: grainLevel(level, on && pressure >= 0 ? 0 : -1), cents });
  grainFilterSend();
  return on;
}
// Where each held note's finger is along its key (MPE's slide), 0 to 1: that note's grains
// are taken from a place of their own. Over an instrument the finger is a place in its note,
// from start to end whatever Place says; over the tune a stretch round the position.
const grainSlides = new Map();
// Each held MIDI note's pressure, 0 to 1 (not there: none heard).
const grainPresses = new Map();
// The pressure as it is used is not the pressure as it comes. A pad's strike is itself a
// burst of pressure, near full for a moment: taken as it comes it opened the filter, or
// raised the level, at the very start of every note, and a pad cut in far harder than a key
// (the user, 2026-12-27). So a note's pressure counts from PRESS_AFTER ms after its start,
// and is followed at a pace (about PRESS_GLIDE ms to get most of the way). 'grainPresses'
// has the pressure in use; 'grainTouches' what came, and the note's level and pitch to send
// it again with.
// It rises slower than it falls, and the filter opens by its square (grainFilterNow): a pad
// held with any weight sends most of its range at once, and the filter still cut in hard
// after the wait (the user, 2026-12-27).
const PRESS_AFTER = 140, PRESS_RISE = 320, PRESS_GLIDE = 90, PRESS_TICK = 20;
const grainTouches = new Map();
let grainPressTimer = 0;
function grainTouch(note, level, cents, pressure, first) {
  const it = grainTouches.get(note);
  if (first || !it) grainTouches.set(note, { level, cents, target: Math.max(0, pressure), born: performance.now(), heard: pressure >= 0 });
  else { it.level = level; it.cents = cents; if (pressure >= 0) { it.target = pressure; it.heard = true; } }
  if (pressure >= 0 && !grainPresses.has(note)) grainPresses.set(note, 0);
  if (!grainPressTimer) grainPressTimer = setInterval(grainPressTick, PRESS_TICK);
}
function grainPressTick() {
  if (!grainTouches.size || !grains || !node) { clearInterval(grainPressTimer); grainPressTimer = 0; return; }
  const now = performance.now(), pace = (ms) => 1 - Math.exp(-PRESS_TICK / (ms / 2)), rise = pace(PRESS_RISE), fall = pace(PRESS_GLIDE);
  let moved = false;
  for (const [note, it] of grainTouches) {
    if (!it.heard) continue;
    const at = grainPresses.get(note) ?? 0, goal = now - it.born < PRESS_AFTER ? 0 : it.target, next = Math.abs(goal - at) < 0.004 ? goal : at + (goal - at) * (goal > at ? rise : fall);
    if (next === at) continue;
    grainPresses.set(note, next);
    moved = true;
    if (grainSet.pressTo === 'level') node.port.postMessage({ type: 'grains-note', note, on: true, level: grainLevel(it.level, next), cents: it.cents });
  }
  if (moved) grainFilterSend();
}
// The shared filter as the fingers have it now: the one set in the card, the cutoff or the
// resonance the slide's in its place while a finger says one, the cutoff opened by the
// pressure on top. One filter for all grains, so the finger furthest along has it. The
// sliders stay where they were set; the curve shows this.
function grainFilterNow() {
  let cutoff = grainSet.filterCutoff, resonance = grainSet.resonance;
  if (grains && grainsKeys && grainSet.filter === 'set') {
    const slide = grainSlides.size ? Math.max(...grainSlides.values()) : -1, press = grainPresses.size ? Math.max(...grainPresses.values()) : 0;
    if (slide >= 0 && grainSet.slideTo === 'cutoff') cutoff = Math.round(slide * 2047);
    if (slide >= 0 && grainSet.slideTo === 'resonance') resonance = Math.round(slide * 15);
    if (grainSet.pressTo === 'cutoff') cutoff = Math.round(cutoff + press * press * (2047 - cutoff));
  }
  return { cutoff, resonance };
}
let grainFilterSent = '';
function grainFilterSend() {
  const now = grainFilterNow(), key = now.cutoff + ',' + now.resonance;
  if (key === grainFilterSent || !grains || !node) return;
  node.port.postMessage({ type: 'grains-set', settings: grainSettings() });
  dirty = true;
}
const grainLevel = (level, pressure) => level * (grainSet.pressTo === 'level' && pressure >= 0 ? 0.7 + 0.6 * pressure : 1);
function grainSlideSend(note) {
  const value = grainSet.slideTo === 'place' ? grainSlides.get(note) : -1;
  if (value < 0) return node.port.postMessage({ type: 'grains-place', note, cycles: 0 });
  node.port.postMessage({ type: 'grains-place', note, cycles: grainSlideCycles(value) });
}
function grainSlide(note, value) {
  if (!grains || !grainsKeys) return;
  grainSlides.set(note, value);
  grainSlideSend(note);
  grainFilterSend();
}
// What the keyboard sends and what the grains make of it, while the card's "MIDI received" is
// open: for when a finger seems to do nothing.
{
  const box = $('grainsMidi'), pre = box.querySelector('pre');
  let timer = 0;
  const show = () => {
    const lines = keyboard?.midiInfo?.() ?? ['The keyboard is not there yet.'];
    const now = grainFilterNow();
    const why = !grains ? 'Grains are off: MIDI plays the keyboard\'s own chip.' : !grainsKeys ? '"From keys" is off: notes do nothing to the grains.' : '';
    const filter = grainSet.filter !== 'set' ? 'the filter is not "Shared, set here", so pressure and slide cannot reach it' : 'cutoff ' + now.cutoff + ' (set ' + grainSet.filterCutoff + '), resonance ' + now.resonance + ' (set ' + grainSet.resonance + ')';
    pre.textContent = [why || 'Grains take the notes.', 'The output graphs show ' + (live ? 'the keyboard\'s own chip.' : 'the lab\'s player (the tune, or the grains).'), 'Pressure: ' + { level: 'level of the note', cutoff: 'opens the filter', off: 'nothing' }[grainSet.pressTo] + '. Slide: ' + { place: 'place of the grains', cutoff: 'filter cutoff', resonance: 'filter resonance', off: 'nothing' }[grainSet.slideTo] + '.',
      'Source: ' + (grainNote ? 'instrument, sound ' + Math.round(grainNote.sound / CLOCK * 1000) + ' ms, grains ' + Math.round(grainLength()) + ' ms, Place at ' + Math.round(grainPlace() / CLOCK * 1000) + ' ms' : 'the tune at ' + (cursor / CLOCK).toFixed(2) + ' s') + '. Filter: ' + grainSet.filter + '.',
      ...[...grainTouches].map(([note, it]) => 'Sent for note ' + note + ': level ' + grainLevel(it.level, grainPresses.has(note) ? grainPresses.get(note) : -1).toFixed(2) + ', pitch ' + it.cents + ' cents, pressure in use ' + (grainPresses.has(note) ? grainPresses.get(note).toFixed(2) : 'none') + ', grains taken ' + (grainSet.slideTo === 'place' && grainSlides.has(note) ? Math.round(grainSlideCycles(grainSlides.get(note)) / CLOCK * 1000) + ' ms from the position (slide)' : 'at the position')), 'Shared filter now: ' + filter, 'Grain notes: ' + ([...new Set([...grainPresses.keys(), ...grainSlides.keys()])].map((note) => note + ' pressure ' + (grainPresses.has(note) ? grainPresses.get(note).toFixed(2) : 'none') + ' slide ' + (grainSlides.has(note) ? grainSlides.get(note).toFixed(2) : 'none')).join('; ') || 'none with pressure or slide'), '', ...lines].join('\n');
  };
  // Still while held, while the pointer is on it and while some of it is selected, so that it can be read and copied.
  let held = false, over = false;
  const tick = () => { if (!held && !over && !(getSelection()?.toString() && pre.contains(getSelection().anchorNode))) show(); };
  pre.addEventListener('pointerenter', () => { over = true; });
  pre.addEventListener('pointerleave', () => { over = false; });
  $('grainsMidiHold').addEventListener('click', (event) => { held = !held; event.currentTarget.setAttribute('aria-pressed', String(held)); });
  $('grainsMidiCopy').addEventListener('click', async (event) => {
    const button = event.currentTarget;
    try { await navigator.clipboard.writeText(pre.textContent); button.textContent = 'Copied'; } catch { getSelection().selectAllChildren(pre); button.textContent = 'Selected: copy with Ctrl+C'; }
    setTimeout(() => { button.textContent = 'Copy'; }, 1500);
  });
  box.addEventListener('toggle', () => { clearInterval(timer); if (box.open) { show(); timer = setInterval(tick, 150); } });
}
// A held note's level or pitch changed under the finger: the note is changed in place.
function grainShape(note, level, cents, pressure = -1) {
  if (!grains || !grainsKeys) return;
  grainTouch(note, level, cents, pressure, false);
  node.port.postMessage({ type: 'grains-note', note, on: true, level: grainLevel(level, grainPresses.has(note) ? grainPresses.get(note) : -1), cents });
}
// A MIDI keyboard's modulation wheel: where the grains are taken from. Over an instrument
// the Place slider; over the tune the timeline's position.
// A MIDI keyboard's volume (lab-keys.js, 'loud'): the page's own volume slider, where it
// stands or by steps of 2.
function midiVolume(value, steps) {
  el.volume.value = steps ? Number(el.volume.value) + value * 2 : Math.round(value * 100);
  el.volume.dispatchEvent(new Event('input', { bubbles: true }));
}
function grainWheel(value) {
  if (!grains) return;
  if (grainNote) { grainSet.place = Math.round(value * 100); grainsChanged(); } else jump(value * end);
}
const grainInputs = {};
// The shared filter's curve, cutoff, resonance and outputs: the Filter card's rows and
// switches again, so that the two filters read the same way.
const grainFilter = (() => {
  const curve = make('canvas', { className: 'curve' });
  curve.setAttribute('role', 'img');
  const slider = (max, key, label) => {
    const input = make('input', { type: 'range', min: '0', max: String(max), step: '1' });
    input.setAttribute('aria-label', label);
    input.addEventListener('input', () => { grainSet[key] = Number(input.value); grainsChanged(); });
    return input;
  };
  const cutoff = slider(2047, 'filterCutoff', 'Shared filter cutoff'), resonance = slider(15, 'resonance', 'Shared filter resonance');
  const cutoffHex = make('span', { className: 'hex' }), resonanceHex = make('span', { className: 'hex' }), kindHex = make('span', { className: 'hex' });
  const cells = [[0x10, 'low-pass', 'Low-pass output'], [0x20, 'band-pass', 'Band-pass output'], [0x40, 'high-pass', 'High-pass output']].map(([bit, name, says]) => {
    const cell = make('button', { type: 'button' }, icon(name, name));
    cell.bit = bit; cell.says = says;
    cell.addEventListener('click', () => {
      // Outputs add up, as on the chip. The last one stays on: none would be silence.
      if (grainSet.kind !== bit) grainSet.kind ^= bit;
      grainsChanged();
    });
    return cell;
  });
  const row = (name, hexCell, what) => make('div', { className: 'row' }, make('span', { className: 'where', textContent: name }), hexCell, what);
  const node = make('div', { className: 'regs shared' }, curve,
    row('cutoff', cutoffHex, make('span', { className: 'editor' }, cutoff)),
    row('resonance', resonanceHex, make('span', { className: 'editor' }, resonance)),
    row('outputs', kindHex, make('span', { className: 'bits' }, ...cells)));
  let last = 0;
  const drag = (event) => {
    const box = curve.getBoundingClientRect();
    last = cutoffAt(Math.max(0, Math.min(1, (event.clientX - box.left) / box.width)), last, 1.5 / box.width);
    grainSet.filterCutoff = last;
    grainSet.resonance = Math.round(15 * Math.max(0, Math.min(1, 1 - (event.clientY - box.top) / box.height)));
    grainsChanged();
  };
  curve.addEventListener('pointerdown', (event) => {
    if (event.button || !scope || GRAIN_OFF.shared()) return;
    curve.setPointerCapture(event.pointerId);
    event.preventDefault();
    last = grainSet.filterCutoff;
    drag(event);
  });
  curve.addEventListener('pointermove', (event) => { if (curve.hasPointerCapture(event.pointerId)) drag(event); });
  return { node, curve, cutoff, resonance, cutoffHex, resonanceHex, kindHex, cells, shows: '' };
})();
function drawGrainCurve() {
  const f = grainFilter;
  if (!inView.has(f.curve)) return;
  const now = grainFilterNow();
  const shows = [now.cutoff, now.resonance, grainSet.kind, grainSet.filter, mos8580, Boolean(scope), devicePixelRatio, sizes.get(f.curve)].join();
  if (shows === f.shows) return;
  f.shows = shows;
  const words = paintCurve(f.curve, now.cutoff, now.resonance, grainSet.kind, false, grainSet.filter === 'tune' ? 'as the tune\'s at the position' : grainSet.filter === 'own' ? 'each grain\'s own' : '');
  f.curve.setAttribute('aria-label', "The grains' shared filter: " + words);
}
function grainSettings() {
  { const now = grainFilterNow(); grainFilterSent = now.cutoff + ',' + now.resonance; }
  // The level follows the overlap, so that many grains are not louder than few.
  const length = grainLength();
  const overlap = Math.max(1, grainSet.density * length / 1000);
  // Over an instrument the scan goes round, and every grain starts, inside the part of the
  // sound a grain still ends in ('bounds' in grains.rs): the recording runs on after the
  // sound, and left to its end the grains were silent for most of every round of a short
  // sound (the user, 2026-12-27). Place and the slide keep the scatter's width from its edges.
  return { from: grainNote ? 0 : -1, to: grainNote ? Math.max(1, grainSpan()) : -1, frozen: grainSet.frozen || grainStill(), scan: grainSet.scan / 100, length, attack: grainSet.attack / 100, density: grainSet.density, scatter: grainScatter(), pitch: grainSet.pitch * 100, detune: grainSet.detune, cutoff: grainSet.cutoff * 100, filter: grainSet.filter, kind: grainSet.kind, filterCutoff: grainFilterNow().cutoff, resonance: grainFilterNow().resonance, jitter: 0.35, level: 1 / Math.sqrt(overlap) };
}
function showGrains(text) {
  const on = $('grainsOn');
  // While they are made the button stays in reach and reads as on: a click takes it back.
  on.disabled = !(end > 0 && complete) && !grains && !grainsMaking;
  on.setAttribute('aria-pressed', String(grains || grainsMaking));
  $('grainsFrozen').setAttribute('aria-pressed', String(grainSet.frozen));
  $('grainsKeys').setAttribute('aria-pressed', String(grainsKeys));
  {
    const song = $('grainsSong'), off = grainSource() < 0 ? 'For an instrument chosen in the list: the tune\'s notes of that instrument then play the grains' : '';
    song.setAttribute('aria-pressed', String(grainsSong && !off));
    song.disabled = Boolean(off);
    song.title = off || 'From the song: the tune plays on without this instrument, and its notes of the instrument start the grains, each at the note\'s pitch. Press Play. A slide or a chord inside a note is not followed: a grain keeps the pitch it started with. The keys play along with From keys on. Up to ' + GRAINS_ALSO_MOST + ' more instruments play as grains with it: pick them in the list with Ctrl and a click.';
  }
  for (const [key, , , , , reads, title] of GRAIN_ROWS) {
    const { input, output, label } = grainInputs[key], off = GRAIN_OFF[key]?.() || '';
    input.value = grainSet[key];
    if (output) output.textContent = reads(grainSet[key]);
    input.disabled = Boolean(off);
    label.classList.toggle('off', Boolean(off));
    if (output) output.classList.toggle('off', Boolean(off));
    input.title = label.title = off || title;
  }
  // The shared filter's own three, laid out as the Filter card has the tune's.
  const f = grainFilter, off = GRAIN_OFF.shared();
  f.node.classList.toggle('off', Boolean(off));
  f.cutoff.value = grainSet.filterCutoff; f.resonance.value = grainSet.resonance;
  f.cutoffHex.textContent = hex(grainSet.filterCutoff, 3).slice(1);
  f.resonanceHex.textContent = grainSet.resonance.toString(16).toUpperCase();
  f.kindHex.textContent = (grainSet.kind >> 4).toString(16).toUpperCase();
  f.cutoff.disabled = f.resonance.disabled = Boolean(off);
  f.cutoff.title = off || 'Cutoff, 11 bits, as the chip\'s registers have it: ' + grainSet.filterCutoff + ' of 2047';
  f.resonance.title = off || 'Resonance: ' + grainSet.resonance + ' of 15';
  for (const cell of f.cells) {
    cell.classList.toggle('on', Boolean(grainSet.kind & cell.bit));
    cell.setAttribute('aria-pressed', String(Boolean(grainSet.kind & cell.bit)));
    cell.disabled = Boolean(off);
    cell.title = off || cell.says + (grainSet.kind === cell.bit ? '. The last output stays on: with none, the grains would not be heard.' : '');
  }
  f.curve.title = off || 'Drag to set the shared filter: left and right for the cutoff, up and down for the resonance. The curve is for a quiet signal: on the 6581 a loud one moves the cutoff.';
  if (text !== undefined) $('grainsSay').textContent = text;
}
function grainsChanged() {
  if (grains && node) node.port.postMessage({ type: 'grains-set', settings: grainSettings() });
  // The place is sent when it changes, and with every change while frozen; a slider moved
  // while the position scans does not send the scan back to its start.
  if (grains && node && grainNote && (grainSet.frozen || grainStill() || grainNote.place !== grainSet.place)) node.port.postMessage({ type: 'grains-seek', at: grainPlace() });
  if (grainNote) grainNote.place = grainSet.place;
  // The fingers' places hang on Place, Frozen and the reach.
  if (grains && node) for (const note of grainSlides.keys()) grainSlideSend(note);
  if (grains && node) for (const [id, it] of grainsAlso) if (it.note) node.port.postMessage({ type: 'grains-also-set', id, settings: grainOf(it.note, grainSettings), at: grainOf(it.note, grainPlace) });
  dirty = true;
  showGrains();
}
async function grainsStart() {
  if (grains || grainsMaking || !(end > 0 && complete)) return;
  // The tune plays on where its notes are to play these grains: another instrument chosen
  // while "From the song" is on (the user, 2027-01-02). An instrument's note is made at once.
  const keep = playing && grainsSong && grainsWould() >= 0;
  if (!keep) pause();
  grainsMaking = true;
  const run = ++grainsRun;
  live = null;
  showGrains(grainsWould() >= 0 ? 'Making the grains of the instrument.' : 'Making the grains: the whole tune is run once.');
  try { await audio(); await context.resume(); } catch (err) {
    if (run === grainsRun) { grainsMaking = false; showGrains('The sound could not start: ' + err.message); }
    return;
  }
  // Stopped, or started anew, while the sound was being opened.
  if (run !== grainsRun || !grainsMaking) return;
  if (node.recording !== opening) sendRecording();
  node.recording = opening;
  grainsOf = instrument;
  grainNote = null;
  // An instrument's note is played by the worker that has the song; with no such worker
  // (a tune too long to compare), the grains are of the tune.
  if (instrument >= 0 && songWorker && workers.includes(songWorker)) return songWorker.postMessage({ job: 'grain', patch: instrument, mos8580, run });
  grainsOf = -1;
  // The player takes the writes in one piece, 8 bytes a write (INPUT_MAX in
  // crates/sid-lab/src/lib.rs); past that it would stop for good. Such a tune plays samples.
  const it = takes[take] || takes[0];
  if ((it.writeCount + (it.extra || []).reduce((sum, part) => sum + part.length / 2, 0)) * 8 > 1 << 24) {
    grainsMaking = false;
    return showGrains('This tune has too many register writes to build grains from the whole tune. Pick an instrument from the list to build grains from that instead.');
  }
  node.port.postMessage({ type: 'grains', on: true, run, chip: shown, at: cursor, settings: grainSettings(), gated: grainsKeys });
}
// The worker's answer: the instrument's note as a recording.
function onGrainNote(m) {
  if (m.also) return onGrainAlso(m);
  if (!grainsMaking || m.run !== grainsRun) return;
  if (m.error) { grainsMaking = false; grainsOf = -1; return showGrains('The instrument could not be played alone: ' + m.error); }
  grainNote = { end: m.end, sound: m.sound || m.end, place: grainSet.place, root: m.root };
  node.port.postMessage({ type: 'grains', on: true, keep: playing && grainsSong, run: m.run, writes: m.writes, end: m.end, root: m.root, at: grainPlace(), settings: grainSettings(), gated: grainsKeys }, [m.writes.buffer]);
}
// Another instrument chosen, or none: the grains are made again, of that.
function grainsFollow() {
  if (!grains || grainsMaking || grainsOf === (songWorker && workers.includes(songWorker) ? instrument : -1)) return;
  grainsStop();
  grainsStart();
}
// The grains that sound, as `undead-sid`'s grain page draws them: the stretch round the
// position that grains can cover, the position in the middle, the scatter shaded. A bar for
// each grain: where in the tune it started and how long it is, the part it has played
// brighter with its window, a mark where it is now. Its height is from its number alone.
let grainView = null;
function drawGrains() {
  const canvas = $('grainsMap');
  if (!inView.has(canvas)) return;
  const [g, w, h] = surface(canvas);
  const scatter = (grainNote ? grainScatter() : grainSet.scatter) / 1000, length = grainLength() / 1000;
  const view = grains ? grainView : null, at = (view ? view.cycle : grainNote ? grainPlace() : cursor) / CLOCK;
  // What is drawn: the stretch round the position that grains can start in. Over the tune that
  // is the scatter, and a finger's slide on top where it moves the place; over an instrument
  // the whole note, since Place and the fingers move all over it. A grain outside the
  // picture was heard and not seen (the user, 2026-12-27).
  const sliding = grainsKeys && grainSet.slideTo === 'place' ? grainSet.reach : 0;
  const reach = Math.max(0.5, (scatter + sliding + length) * 1.15);
  const [lo, hi] = grainNote ? [0, Math.max(grainNote.end / CLOCK, length)] : [at - reach, at + reach];
  const x = (seconds) => (seconds - lo) / (hi - lo) * w;
  g.fillStyle = style['--accent-2'];
  g.globalAlpha = 0.12;
  g.fillRect(x(at - scatter), 0, x(at + scatter) - x(at - scatter), h);
  g.globalAlpha = 1;
  g.fillStyle = style['--text'];
  g.fillRect(Math.round(x(at)), 0, 1, h);
  if (!view) return;
  // The reports come some thirty times a second: between two the grains run on by the clock.
  const lead = Math.min(0.1, (performance.now() - view.at) / 1000) * view.rate;
  for (let i = 0; i * 4 < view.views.length; i++) {
    const start = view.views[i * 4], length = Math.max(1, view.views[i * 4 + 2]), age = Math.min(length, view.views[i * 4 + 1] + lead), serial = view.views[i * 4 + 3];
    const x0 = x(start / view.rate), x1 = x((start + length) / view.rate), xa = x((start + age) / view.rate);
    const y = 8 + ((serial * 0.618033989) % 1) * (h - 16), t = age / length;
    g.fillStyle = style['--accent-2'];
    g.globalAlpha = 0.25;
    g.fillRect(x0, y, Math.max(1, x1 - x0), 2);
    g.globalAlpha = 0.35 + 0.65 * (0.5 - 0.5 * Math.cos(2 * Math.PI * t));
    g.fillRect(x0, y - 1, Math.max(1, xa - x0), 4);
    g.globalAlpha = 1;
    g.fillStyle = style['--text'];
    g.fillRect(xa - 1, y - 3, 2, 8);
  }
}
function grainsStop() {
  if (node && (grains || grainsMaking)) node.port.postMessage({ type: 'grains', on: false });
  grains = grainsMaking = false;
  grainsRun++;   // answers still on their way are about grains that are gone
  grainView = null; grainNote = null; grainsOf = -1; grainSlides.clear(); grainPresses.clear(); grainTouches.clear();
  grainSongSend();
  dirty = true;
  showGrains('');
}
function onGrains(m) {
  if (m.type === 'grains') {
    // Only what is about the grains asked for last: see grainsRun.
    if (m.run !== grainsRun) return;
    grainsMaking = false;
    grains = m.on;
    grainsMs = m.ms;
    grainView = null;
    dirty = true;
    if (!m.on) { grainNote = null; grainsOf = -1; }
    grainSongSend();
    showGrains(m.on ? 'Made in ' + (m.ms / 1000).toFixed(1) + ' s.' : '');
    // Another instrument may have been chosen while these were made.
    if (m.on) grainsFollow();
  } else if (grains) {
    grainView = { views: m.views, rate: m.rate, at: performance.now(), cycle: m.cycle };
    if (!grainSet.frozen && !grainNote) { cursor = Math.max(0, Math.min(m.cycle, end)); reveal(cursor); }
    dirty = true;
    $('grainsSay').textContent = m.sounding + ' grains of ' + (grainNote ? (score?.patches[grainsOf]?.name ?? 'an instrument') + (grainLength() < grainSet.length ? ' (' + Math.round(grainLength()) + ' ms long, as its note is)' : '') : 'the tune') + ([...grainsAlso].some(([, it]) => it.note) ? ', with ' + [...grainsAlso].filter(([, it]) => it.note).map(([index]) => score?.patches[index]?.name ?? 'an instrument').join(', ') + ' as grains too' : '') + ', made in ' + (grainsMs / 1000).toFixed(1) + ' s' + (m.dropped ? ', ' + m.dropped + ' dropped (12-chip limit reached)' : '');
  }
}
{
  for (const [key, label, min, max, step, reads, title] of GRAIN_ROWS) {
    // A list where the row has choices, a slider else.
    const list = Array.isArray(min);
    const input = list ? make('select', { title }, ...min.map(([value, textContent]) => make('option', { value, textContent }))) : make('input', { type: 'range', min: String(min), max: String(max), step: String(step), title });
    const output = list ? null : make('output'), name = make('span', { textContent: label, title });
    input.setAttribute('aria-label', label);
    input.addEventListener(list ? 'change' : 'input', () => { grainSet[key] = list ? input.value : Number(input.value); grainsChanged(); });
    grainInputs[key] = { input, output, label: name };
    $('grainsRows').append(...[name, input, output].filter(Boolean));
    if (key === 'filter') $('grainsRows').append(grainFilter.node);
  }
  const preset = $('grainsPreset');
  preset.append(make('option', { value: '', textContent: 'Preset' }), ...Object.keys(GRAIN_PRESETS).map((name) => make('option', { value: name, textContent: name })));
  preset.addEventListener('change', () => { if (GRAIN_PRESETS[preset.value]) Object.assign(grainSet, GRAIN_PRESETS[preset.value]); preset.value = ''; grainsChanged(); });
  $('grainsOn').addEventListener('click', () => (grains || grainsMaking ? grainsStop() : grainsStart()));
  $('grainsFrozen').addEventListener('click', () => { grainSet.frozen = !grainSet.frozen; grainsChanged(); });
  $('grainsKeys').addEventListener('click', () => {
    grainsKeys = !grainsKeys;
    // Notes held on the keyboard's own chip, or as grains, are let go with the change.
    grainSlides.clear(); grainPresses.clear(); grainTouches.clear();
    if (node && grains) { node.port.postMessage({ type: 'grains-note', note: -1, on: false }); node.port.postMessage({ type: 'grains-gated', on: grainsKeys || grainsSongOf >= 0 }); }
    grainsChanged();
  });
  $('grainsSong').addEventListener('click', () => {
    grainsSong = !grainsSong;
    grainSongSend();
    // Without the tune's notes the grains are in the tune's place again.
    if (!grainsSong && grains && playing) pause();
    grainsChanged();
  });
  showGrains();
}

// How long the sound takes from the worklet to the speakers, in seconds. Firefox is never
// asked: reading outputLatency waits for its audio thread, which can be waiting for this
// one, and then the page hangs for good (Firefox 161). Others are asked now and then, and
// for every frame at first: Chrome starts at 0 and takes most of a second to the real value.
const ASSUMED_LATENCY = 0.04;
const FIREFOX = CSS.supports('-moz-appearance', 'none');
let latency = ASSUMED_LATENCY, latencyRead = -Infinity;
function outputDelay() {
  if (!FIREFOX && (context.currentTime < 2 || performance.now() - latencyRead > 1000)) {
    latencyRead = performance.now();
    latency = (context.baseLatency || 0) + (context.outputLatency || 0);
  }
  return latency;
}

// What is heard now.
// The audio thread's time, for the page to draw by. The context's own clock moves in steps
// here, and in Firefox unevenly while a tune keeps the audio thread busy: it stood still for a
// frame and then went 40 ms on, which the timeline showed as a stutter. It is never ahead, so
// the latest it has been, against the page's clock, is where it is; that eases back by a
// tenth of a millisecond a reading, to follow a clock that runs slower than the page's.
let clockAhead = -Infinity;
function audioTime() {
  const page = performance.now() / 1000, ahead = context.currentTime - page;
  // A context that stood still (suspended, or the device changed) starts over.
  clockAhead = ahead > clockAhead || ahead < clockAhead - 0.2 ? ahead : clockAhead - 0.0001;
  return page + clockAhead;
}
function position() {
  if (!playing || !context) return cursor;
  let at = heard.cycle + (audioTime() - heard.time - outputDelay()) * CLOCK * speed;
  if (loop && heard.cycle >= loop[0] && at < loop[0]) at += loop[1] - loop[0];
  return Math.max(0, Math.min(at, end));
}

function jump(cycle, keepView) {
  cursor = Math.max(0, Math.min(cycle, end));
  heard = { cycle: cursor, time: context ? context.currentTime : 0 };
  if (node && playing) node.port.postMessage({ type: 'jump', at: cursor });
  if (node && grains && !grainNote) node.port.postMessage({ type: 'grains-seek', at: cursor });
  if (!keepView) reveal(cursor);
  dirty = true;
}

function setLoop(range) {
  loop = range && range[1] - range[0] > CLOCK / 10 ? range.map(Math.round) : null;
  if (node) node.port.postMessage({ type: 'loop', loop });
  if (loop && playing && (position() < loop[0] || position() > loop[1])) jump(loop[0], true);
  updateButtons();
  dirty = true;
}

function setChip(chip) {
  mos8580 = chip;
  keyboard?.model();
  if (node) node.port.postMessage({ type: 'model', mos8580 });
  updateButtons();
  overviewDirty = dirty = true;
  tell();
}

// ---- words around the timeline ----

function say(text, bad) {
  el.status.textContent = text || '';
  el.status.classList.toggle('bad', Boolean(bad));
}

function tell() {
  const parts = [];
  if (progress.trace < 1) parts.push('Recording the tune: ' + Math.round(progress.trace * 100) + ' %');
  if (progress.notes < 1) parts.push('Finding the notes: ' + Math.round(progress.notes * 100) + ' %');
  else if (progress.noNotes) parts.push('No notes were found: ' + progress.noNotes);
  else if (score) {
    const unnamed = score.unnamed;
    parts.push(plural(score.notes.length, 'note') + ' by ' + plural((about?.chips || 1) > 1 ? score.patches.filter((patch) => patch.count).length : score.patches.length, 'instrument') + (about?.chips > 1 ? ' on SID ' + (shown + 1) : '') + (unnamed ? ', ' + unnamed + ' without a MIDI note' : '') + (found?.facts.voiceSamples ? ', read from sampled sound' : ''));
  }
  if (tune?.left?.length) parts.push(tune.synth ? 'Played by the whole synth and not drawn here: ' + tune.synth.join(', ') : tune.unplayed ? 'Not played: ' + tune.left.join(', ') + ' (' + tune.unplayed + ')' : 'Making the sound of ' + tune.left.join(', ') + ', which the whole synth plays');
  if (progress.stopped) parts.push('The recording ends at ' + clock(end) + ': ' + progress.stopped);
  if (progress.states) parts.push('Exact jumps are not available: ' + progress.states);
  if (progress.noReplay) parts.push('The extracted notes cannot be played: ' + progress.noReplay);
  if (complete && !progress.states && takes[take].ready[mos8580] < end - 2 * point) parts.push('Exact jumps up to ' + clock(takes[take].ready[mos8580]));
  if (playing && progress.approximate) parts.push('This is ahead of the exact part, so envelopes and filter may differ a little from what they are when played from the start');
  say(parts.join('. ') + (parts.length ? '.' : ''), progress.stopped || progress.noNotes);
}

function updateButtons() {
  const has = end > 0;
  el.play.disabled = !has;
  $('restart').disabled = !has;
  const does = playing ? 'Pause' : 'Play';
  if (el.play.getAttribute('aria-label') !== does) {
    el.play.setAttribute('aria-label', does);
    el.play.title = does + '. Key: Space';
    el.play.replaceChildren(icon(does.toLowerCase()));
  }
  el.loop.disabled = !has;
  el.loop.setAttribute('aria-pressed', String(Boolean(loop)));
  el.chip0.setAttribute('aria-pressed', String(!mos8580));
  el.chip1.setAttribute('aria-pressed', String(Boolean(mos8580)));
  el.take0.setAttribute('aria-pressed', String(!take));
  el.take1.setAttribute('aria-pressed', String(Boolean(take)));
  el.take1.disabled = !takes[1];
  grainsFollow();
  showGrains();
  el.sids.hidden = !about || about.chips < 2;
  [...el.sids.children].forEach((button, chip) => { button.hidden = chip >= (about?.chips || 1); button.setAttribute('aria-pressed', String(chip === shown)); });
  el.byInstrument.setAttribute('aria-pressed', String(!byVoice));
  el.byVoice.setAttribute('aria-pressed', String(byVoice));
  showStaff();
  el.follow.setAttribute('aria-pressed', String(following));
  el.noteBack.disabled = el.noteOn.disabled = !score;
  el.noteLoop.disabled = selected < 0;
  el.exportOpen.disabled = !has;
  el.forget.hidden = !tune;
  el.exportRun.disabled = !has || exporting;
}

// The chip the header names: "either" is a tune made to sound right on both, played here on
// the 6581 unless the 8580 is chosen.
const madeFor = (model) => model === 'either' ? 'made for either chip' : model ? 'made for the ' + model : 'chip not named';
const tuneCaveats = () => about ? caveatsOf(about) : [];
function caveatsOf(about) {
  const caveats = [];
  if (about.chips > 1) caveats.push('Made for ' + about.chips + ' chips: all of them are heard, and an export has them all. SID 1, 2 and 3 over the timeline choose the chip shown, each with its own mutes, held registers and transpositions.');
  if (about.busy) caveats.push('About ' + about.busy + ' notes a second: this tune is not played with notes and instruments (it plays sampled sound, or writes patterns straight to the registers), so the notes, the instruments and an export say little about it.');
  if (about.host === 'MUS') caveats.push('Sidplayer music (.mus): the original heard here is played by rules measured on the Sidplayer program, not by that program.' + (about.chips > 1 ? ' Six voices: the second file (.str) is played as a second song on a second chip, which is assumed, not measured on a stereo player.' : ''));
  if (tune?.sid) caveats.push('A song in the .sidsong format: the notes and the instruments are the file\'s own, with nothing guessed. What is recorded and heard as the original is a .sid file made of the song here, and an export is made of that file.');
  if (about.playsid) caveats.push('Made for PlaySID, which plays samples differently from a C64: what the lab finds about samples may be wrong.');
  return caveats;
}

// The details last shown, kept while the same tune runs again (another song, machine or
// length), so that the title, the line under it and the song stepper do not go away and
// come back, moving the page.
let aboutShown = null;
function show() {
  el.empty.hidden = true;
  el.bench.hidden = el.mix.hidden = false;
  if (about) aboutShown = { bytes: tune.bytes, about };
  const shown = about ?? (aboutShown?.bytes === tune.bytes ? aboutShown.about : null);
  el.title.textContent = shown ? shown.title || tune.name : tune.name;
  el.by.textContent = shown ? [shown.author, shown.released, (shown.host === 'MUS' ? 'Sidplayer music' : shown.host) + ' at ' + shown.rate.toFixed(0) + ' calls a second', (shown.host === 'MUS' || fileNtsc(tune.bytes) ? 'NTSC' : 'PAL') + (shown.host !== 'MUS' && shown.ntsc !== fileNtsc(tune.bytes) ? ', run as ' + (shown.ntsc ? 'NTSC' : 'PAL') : ''), madeFor(shown.model)].filter(Boolean).join(' · ') : '';
  // What the lab cannot model, said once the tune has run.
  const caveats = shown ? caveatsOf(shown) : [];
  el.caveat.hidden = !caveats.length;
  el.caveat.textContent = caveats.join(' ');
  const ntsc = about ? about.ntsc : machine ?? fileNtsc(tune.bytes);
  el.machine0.setAttribute('aria-pressed', String(!ntsc));
  el.machine1.setAttribute('aria-pressed', String(ntsc));
  el.machine0.disabled = el.machine1.disabled = !hasFlags(tune.bytes);
  el.songs.hidden = !shown || shown.songs < 2;
  if (shown) el.song.textContent = 'Song ' + (song + 1) + ' of ' + shown.songs;
  el.songBack.disabled = song <= 0;
  el.songOn.disabled = !shown || song >= shown.songs - 1;
  showInstruments();
  showMatch();
  showFindings();
  showNote();
  updateButtons();
  overviewDirty = dirty = true;
}

const colorName = (patch) => patch >= 0 && patch < COLORS ? '--i' + (patch + 1) : '--i-other';

// Where in the recording each instrument plays, as the list shows it: a path for each, one
// step wide for even the shortest note.
const USE_STEPS = 150;
function findUses() {
  const total = overviewLength();
  score.voices = [[], [], []];
  score.uses = score.patches.map(() => ({ steps: new Uint8Array(USE_STEPS), first: Infinity, last: 0 }));
  for (const note of score.notes) {
    score.voices[note[VOICE]].push(note);
    const use = score.uses[note[PATCH]];
    if (!use) continue;
    use.first = Math.min(use.first, note[START]); use.last = Math.max(use.last, note[END]);
    const from = Math.min(USE_STEPS - 1, Math.floor(note[START] / total * USE_STEPS));
    use.steps.fill(1, from, Math.max(from + 1, Math.min(USE_STEPS, Math.ceil(note[END] / total * USE_STEPS))));
  }
  for (const use of score.uses) {
    use.path = '';
    for (let from = 0; from < USE_STEPS; from++) {
      if (!use.steps[from]) continue;
      let to = from;
      while (use.steps[to]) to++;
      use.path += 'M' + from + ' 0H' + to + 'V1H' + from + 'Z';
      from = to;
    }
  }
}

function useStrip(use) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg'), path = document.createElementNS(svg.namespaceURI, 'path');
  svg.setAttribute('viewBox', '0 0 ' + USE_STEPS + ' 1');
  svg.setAttribute('preserveAspectRatio', 'none');
  path.setAttribute('d', use.path);
  svg.append(path);
  const strip = make('span', { className: 'use' }, svg);
  strip.setAttribute('aria-hidden', 'true');
  return strip;
}

// The instruments with a note held at the position are lit, and a line shows the position in
// the strips. While playing, a note that came and went since the last time counts too.
let items = [], lit = new Set(), litAt = 0, litStep = -1;
function drawInstruments(now) {
  if (!score || !items.length) return;
  const since = playing && now > litAt && now - litAt < CLOCK / 4 ? litAt : now;
  litAt = now;
  const on = new Set();
  for (const notes of score.voices) {
    for (let i = after(notes.length, (index) => notes[index][START], now) - 1; i >= 0; i--) {
      if (notes[i][END] > now || notes[i][START] > since) on.add(notes[i][PATCH]);
      if (notes[i][START] <= since) break;
    }
  }
  for (const index of lit) if (!on.has(index)) items[index]?.classList.remove('on');
  for (const index of on) if (!lit.has(index)) items[index]?.classList.add('on');
  lit = on;
  const step = Math.round(Math.min(1, now / overviewLength()) * 2 * USE_STEPS);
  if (step !== litStep) {
    litStep = step;
    for (const item of itemsSeen) item.style.setProperty('--at', atOf());
  }
}
// The position's line in the strips is set on the rows in sight alone: set on the list, it
// has Firefox work out the style of every row again, a quarter of a second for 4,000 of them.
const atOf = () => Math.max(0, litStep) / (2 * USE_STEPS) * 100 + '%';
const itemsSeen = new Set();
const itemsWatch = new IntersectionObserver((entries) => {
  for (const { target, isIntersecting } of entries) {
    if (isIntersecting) { itemsSeen.add(target); target.style.setProperty('--at', atOf()); } else itemsSeen.delete(target);
  }
}, { rootMargin: '200px' });

function showInstruments() {
  el.instruments.replaceChildren();
  items = []; lit = new Set(); dirty = true;
  itemsWatch.disconnect(); itemsSeen.clear();
  if (!score) return void el.instruments.append(make('p', { className: 'muted', textContent: 'Listed when the notes are found.' }));
  keepChosen();
  if (!score.uses) findUses();
  score.patches.forEach((patch, index) => {
    const use = score.uses[index];
    const swatch = make('i', { className: 'swatch' });
    const title = plural(patch.count, 'note') + (use.path ? ', from ' + clock(use.first) + ' to ' + clock(use.last) : '');
    const button = make('button', { type: 'button', className: 'name', title }, swatch, make('span', { className: 'label', textContent: patch.name }), make('i', { className: 'mark', title: 'Changed in the editor' }), make('span', { className: 'count', textContent: patch.count }), useStrip(use));
    button.setAttribute('aria-pressed', String(index === instrument));
    button.addEventListener('click', (event) => {
      if (event.ctrlKey || event.metaKey) { if (!group.delete(index)) group.add(index); return showGroup(); }
      instrument = instrument === index ? -1 : index;
      if (selected >= 0 && score.notes[selected][PATCH] !== instrument) selected = -1;
      showInstruments();
      showNote();
      updateButtons();
      dirty = true;
    });
    const mute = make('button', { type: 'button', className: 'mute', title: 'Mute ' + patch.name + '. Key: M, for the selected instrument', patch: index }, icon('sound'), icon('silent'));
    mute.setAttribute('aria-label', 'Mute ' + patch.name);
    mute.setAttribute('aria-pressed', String(muted.has(index)));
    mute.addEventListener('click', () => muteInstrument(index));
    const shift = make('select', { className: 'shift', title: 'Play ' + patch.name + ' higher or lower, in semitones. The timeline shows the notes where they are played; an export keeps the tune\'s own.' });
    shift.setAttribute('aria-label', 'Transpose ' + patch.name);
    for (let s = 24; s >= -24; s--) shift.append(make('option', { value: String(s), textContent: s > 0 ? '+' + s : String(s) }));
    shift.value = String(transposes.get(index) || 0);
    shift.classList.toggle('set', transposes.has(index));
    shift.addEventListener('change', () => { transpose(index, Number(shift.value)); shift.classList.toggle('set', transposes.has(index)); });
    const item = make('div', { hidden: (about?.chips || 1) > 1 && !patch.count, className: 'item' + (muted.has(index) ? ' muted' : '') + (edits[index] ? ' edited' : '') }, button, shift, mute);
    item.style.setProperty('--color', 'var(' + colorName(index) + ')');
    items.push(item);
    itemsWatch.observe(item);
    el.instruments.append(item);
  });
  if (score.patches.length > COLORS) el.instruments.append(make('p', { className: 'muted fine', textContent: 'The eight most used have a color of their own.' }));
  showGroup();
  showLegend();
}

function showLegend() {
  const entry = (color, text) => { const i = make('i'); i.style.background = 'var(' + color + ')'; return make('span', {}, i, text); };
  el.legend.replaceChildren(entry('--v1', 'voice 1'), entry('--v2', 'voice 2'), entry('--v3', 'voice 3'),
    make('span', { textContent: 'Box: the MIDI note. Line: the pitch in the registers. Striped: noise, whose MIDI number is not an audible pitch. CPU time: the share of the time between two calls that the tune\'s code runs, excluding screen cycles on a real machine. Register writes: solid for value changes, faint for repeated writes.' }));
}

// What an instrument's pitch table does, in words, and the MIDI notes it passes through.
function pitchText(patch, root) {
  const steps = patch.steps;
  if (patch.end[0] === 'swell') {
    const [, delay, low, high, , cents, growth, calls] = patch.end;
    return { text: 'a vibrato that grows' + (delay ? ', after ' + plural(delay, 'call') : '') + ': one swing takes ' + plural(2 * (high - low), 'call') + ', between ' + signed(low) + ' and ' + signed(high) +
      ' times a size of ' + plural(cents, 'cent') + ' at first, which grows by ' + growth + ' in the frequency register every call' + (calls ? ' for ' + plural(calls, 'call') : ''), keys: [] };
  }
  if (!steps.length) return { text: 'steady', keys: [] };
  const show = steps.slice(0, 16).map(([fixed, value]) => fixed ? hex(value, 4) : value === 0 ? '0' : signed(value / 100));
  let text = show.join(' ') + (steps.length > 16 ? ' … (' + steps.length + ' steps)' : '');
  const [kind, a, b] = patch.end;
  if (kind === 'loop') text += a ? ', then repeats from step ' + (a + 1) : ', repeated';
  else if (kind === 'slide') text += ', then slides ' + signed(a) + ' a call' + (b ? ' for ' + plural(b, 'call') : '');
  else if (steps.length > 1) text += ', then stays';
  const relative = steps.slice(kind === 'loop' ? a : 0).filter(([fixed]) => !fixed).map(([, cents]) => cents);
  const whole = relative.length > 0 && relative.every((cents) => Math.abs(cents - Math.round(cents / 100) * 100) <= 15);
  const keys = whole && kind === 'loop' && root >= 0 ? [...new Set(relative.map((cents) => root + Math.round(cents / 100)))].sort((x, y) => x - y) : [];
  return { text, keys: keys.length > 1 ? keys : [] };
}

function pulseText([kind, a, b, c]) {
  const width = (value) => (value / 40.95).toFixed(0) + ' %';
  if (kind === 'fixed') return width(a);
  if (kind === 'sweep') return 'from ' + width(a) + ', ' + signed(b) + ' a call';
  if (kind === 'wrap') return 'from ' + width(a) + ', ' + signed(b) + ' a call, round past the end';
  if (kind === 'swing') return width(a) + ' to ' + width(b) + ' and back, ' + c + ' a call';
  return 'not used';
}

const facts = (list) => make('dl', { className: 'facts' }, ...list.filter(([, value]) => value).flatMap(([name, value]) => [make('dt', { textContent: name }), make('dd', { textContent: value })]));

function instrumentView(index, root) {
  const patch = score.patches[index];
  const pitch = pitchText(patch, root);
  const keys = new Map();
  for (const note of score.notes) if (note[PATCH] === index && note[ROOT] >= 0) keys.set(note[ROOT], (keys.get(note[ROOT]) || 0) + 1);
  const played = [...keys].sort((a, b) => a[0] - b[0]);
  const heading = make('h3', { textContent: 'Instrument ' + patch.name });
  return [heading, ...patchButtons(index), facts([
    ['Plays', plural(patch.count, 'note') + (played.length ? ', ' + noteName(played[0][0]) + ' to ' + noteName(played[played.length - 1][0]) : '')],
    ['MIDI notes', played.map(([key, count]) => noteName(key) + ' (' + key + ') ×' + count).join(', ')],
    ['In the export', 'MIDI track "' + patch.name + '", number ' + (index + 1)],
    ['Envelope', envelopeText(patch.adsr >> 8, patch.adsr & 255)],
    ['Waveform', patch.wave.map(([control, calls], i) => waveText(control) + (i < patch.wave.length - 1 ? ' for ' + plural(calls, 'call') : '')).join(', then ')],
    ['Pulse width', patch.wave.some(([control]) => control & 0x40) ? pulseText(patch.pulse) : ''],
    ['Pitch, semitones', pitch.text],
    ['Filter', patch.filter ? modeText(patch.filter[0]) + ', cutoff ' + patch.filter[1] + '/2047, resonance ' + patch.filter[2] + '/15' : 'not used'],
    ['After the note', patch.cut ? 'envelope set to ' + hex(patch.cut[1], 4) + ' after ' + plural(patch.cut[0], 'call') : ''],
    ...movesOf(index),
  ]), ...patchView(index)];
}

// ---- the instrument editor ----

// An edited line as the synth plays it, from the page's own wasm: { sound } or { error }.
function playLine(line) {
  if (!scope?.edit_play || !instrumentsMade) return { error: 'the editor is not ready' };
  const bytes = new TextEncoder().encode(line);
  const at = scope.lab_input(bytes.length);
  if (!at) return { error: 'the line is too long' };
  new Uint8Array(scope.memory.buffer, at, bytes.length).set(bytes);
  const ok = scope.edit_play(bytes.length, instrumentsMade.frame);
  const text = new TextDecoder().decode(new Uint8Array(scope.memory.buffer, scope.lab_text(), scope.lab_text_length()).slice());
  return ok ? { sound: JSON.parse(text) } : { error: text };
}
const lineOf = (index) => edits[index]?.line ?? instrumentsMade?.lines[index];
// Takes an edited line: the keyboard plays it, the list marks it, the browser keeps it.
// The instrument chosen in the list, kept in this browser by tune and song, with its name so
// that another analysis of the tune does not choose another instrument in its place.
const CHOSEN_KEY = 'undead-sid.lab.chosen', CHOSEN_MOST = 200;
function chosenKey() {
  if (!tune || !md5Of) return '';
  tune.md5 ??= md5Of(tune.bytes);
  return tune.md5 + ':' + song;
}
function readChosen() {
  try { return JSON.parse(localStorage.getItem(CHOSEN_KEY) || '{}') || {}; } catch { return {}; }
}
function recallChosen() {
  const kept = readChosen()[chosenKey()];
  if (kept && score.patches[kept.index]?.name === kept.name) instrument = kept.index;
}
function keepChosen() {
  const key = chosenKey();
  if (!key || !score) return;
  const all = readChosen(), now = instrument >= 0 ? { index: instrument, name: score.patches[instrument]?.name, at: Date.now() } : null;
  if (all[key]?.index === now?.index && all[key]?.name === now?.name) return;
  if (now) all[key] = now; else delete all[key];
  // The most recent only.
  const keys = Object.keys(all).sort((a, b) => all[b].at - all[a].at);
  for (const old of keys.slice(CHOSEN_MOST)) delete all[old];
  try { localStorage.setItem(CHOSEN_KEY, JSON.stringify(all)); } catch { /* no storage, or full */ }
}

function setLine(index, line) {
  const original = instrumentsMade.lines[index];
  if (editor.same(line, original)) return resetLine(index);
  const made = playLine(line);
  if (made.error) return made.error;
  edits[index] = { line, original };
  keyboard?.replace(index, made.sound);
  keepEdits();
  return '';
}
function resetLine(index) {
  delete edits[index];
  if (soundsMade) keyboard?.replace(index, soundsMade[index]);
  keepEdits();
  return '';
}
let keepTimer = 0;
function keepEdits() {
  replayEdits();
  // Kept a moment after the last change: a drag changes the line at every move.
  clearTimeout(keepTimer);
  const key = editKey, kept = { ...edits };
  if (key) keepTimer = setTimeout(() => editor?.save(key, kept), 400);
  for (const [index, item] of items.entries()) item.classList.toggle('edited', Boolean(edits[index]));
}
// The edits kept for this tune, where the analysis still gives the line they were made from.
async function restoreEdits() {
  if (!editor || !md5Of || !instrumentsMade || !tune) return;
  const key = md5Of(tune.bytes) + ':' + song, made = instrumentsMade;
  editKey = key;
  const kept = await editor.load(key);
  if (instrumentsMade !== made) return;
  for (const [index, { line, original }] of Object.entries(kept)) {
    if (made.lines[index] !== original) continue;
    const played = playLine(line);
    if (played.error) continue;
    edits[index] = { line, original };
    keyboard?.replace(Number(index), played.sound);
  }
  keepEdits();
  showNote();
  showEditor();
}
function saveBank() {
  if (!editor || !instrumentsMade) return;
  const lines = instrumentsMade.lines.map((line, index) => lineOf(index));
  const text = editor.bank({ title: about?.title, author: about?.author, released: about?.released, song, rate: instrumentsMade.rate, lines });
  const base = (tune?.name || 'tune').replace(/\.[^.]*$/, '').replace(/[^A-Za-z0-9-]+/g, '_').replace(/^_+|_+$/g, '').slice(0, 40) || 'tune';
  const link = make('a', { href: URL.createObjectURL(new Blob([text], { type: 'text/plain' })), download: base + (song ? '-' + (song + 1) : '') + '.sidpatch' });
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(link.href), 60000);
}
// Edit, Back to the tune's and Save bank, right under the instrument's heading.
function patchButtons(index) {
  if (!editor || !instrumentsMade?.lines[index]) return [];
  const edit = make('button', { type: 'button', textContent: 'Edit', title: 'Change this instrument in a window over the timeline: the keyboard plays it as changed' });
  edit.addEventListener('click', () => openEditor(index));
  const back = make('button', { type: 'button', textContent: 'Back to the tune\'s', title: 'Undo every change to this instrument', hidden: !edits[index] });
  back.addEventListener('click', () => { resetLine(index); showNote(); showEditor(); });
  const save = make('button', { type: 'button', textContent: 'Save bank', title: 'Every instrument of the tune as a .sidpatch bank, with your changes, in the track order of an export. Drop it on the plugin\'s panel.' });
  save.addEventListener('click', saveBank);
  return [make('div', { className: 'bar small' }, edit, back, save)];
}
function patchView(index) {
  if (!editor || !instrumentsMade?.lines[index]) return [];
  return [make('h3', { textContent: 'Patch' + (edits[index] ? ', changed' : '') }), make('code', { className: 'patchLine', textContent: lineOf(index) })];
}

// The editor's window (declared at the top): not modal, so the keyboard and the list stay in
// reach while it is open.
function openEditor(index, focus = true) {
  editing = index;
  if (!editWindow) {
    editWindow = make('dialog', { className: 'editWindow' });
    editWindow.setAttribute('aria-label', 'Instrument editor');
    // Escape closes it wherever the focus is, before the page's own use of the key.
    document.addEventListener('keydown', (event) => {
      if (event.key !== 'Escape' || !editWindow.open) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      closeEditor();
    }, true);
    // Dragged by its head (not its buttons), kept inside the window; where it was left it
    // opens again until the page is reloaded.
    let from = null;
    const place = (left, top) => {
      const box = editWindow.getBoundingClientRect();
      left = Math.max(0, Math.min(innerWidth - Math.min(box.width, 120), left));
      top = Math.max(0, Math.min(innerHeight - 40, top));
      Object.assign(editWindow.style, { left: left + 'px', top: top + 'px', maxHeight: 'calc(100vh - ' + Math.round(top + 16) + 'px)' });
    };
    editWindow.addEventListener('pointerdown', (event) => {
      if (event.button || !event.target.closest('.editHead') || event.target.closest('button, input, select, a')) return;
      const box = editWindow.getBoundingClientRect();
      from = { x: event.clientX - box.left, y: event.clientY - box.top };
      editWindow.setPointerCapture(event.pointerId);
      event.preventDefault();
    });
    editWindow.addEventListener('pointermove', (event) => { if (from && editWindow.hasPointerCapture(event.pointerId)) place(event.clientX - from.x, event.clientY - from.y); });
    const drop = () => { from = null; };
    editWindow.addEventListener('pointerup', drop);
    editWindow.addEventListener('pointercancel', drop);
    addEventListener('resize', () => { if (editWindow.style.left) place(parseFloat(editWindow.style.left), parseFloat(editWindow.style.top)); });
    document.body.append(editWindow);
  }
  showEditor();
  if (!editWindow.open) editWindow.show();
  if (focus) editWindow.querySelector('.patchEdit button, .patchEdit input')?.focus({ preventScroll: true });
}
function closeEditor() {
  editing = -1;
  editWindow?.close();
}
function showEditor() {
  if (!editWindow?.open && editing < 0) return;
  const index = editing;
  if (!editor || index < 0 || !instrumentsMade?.lines[index]) return closeEditor();
  const name = score.patches[index]?.name || 'instrument';
  const line = make('code', { className: 'patchLine', textContent: lineOf(index) });
  const problem = make('p', { className: 'warn fine', hidden: true });
  const title = make('h2', { textContent: 'Instrument ' + name + (edits[index] ? ', changed' : '') });
  const close = make('button', { type: 'button', className: 'only', title: 'Close. Key: Escape' }, icon('close'));
  close.setAttribute('aria-label', 'Close the editor');
  close.addEventListener('click', closeEditor);
  const back = make('button', { type: 'button', textContent: 'Back to the tune\'s', title: 'Undo every change to this instrument', hidden: !edits[index] });
  back.addEventListener('click', () => { resetLine(index); showNote(); showEditor(); });
  const save = make('button', { type: 'button', textContent: 'Save bank', title: 'Every instrument of the tune as a .sidpatch bank, with your changes, in the track order of an export' });
  save.addEventListener('click', saveBank);
  const p = editor.parse(lineOf(index));
  const fields = p ? editor.form(make, p, () => {
    const error = setLine(index, editor.compose(p));
    problem.hidden = !error;
    problem.textContent = error ? 'Not played: ' + error : '';
    line.textContent = lineOf(index);
    back.hidden = !edits[index];
    title.textContent = 'Instrument ' + name + (edits[index] ? ', changed' : '');
    showNote();
  }, null, icon, filterChip, 'var(' + colorName(index) + ')') : make('p', { className: 'warn', textContent: 'This line cannot be edited here.' });
  editWindow.replaceChildren(
    make('div', { className: 'editHead' }, title, back, save, close),
    make('p', { className: 'muted fine', textContent: 'The keys play it as changed. Save bank writes every instrument of the tune, in the order of an export\'s tracks.' }),
    fields, problem, line);
}

// The cutoff under the pointer, as a fraction of the log axis from 20 Hz to 20 kHz: the
// register value whose frequency is drawn there. The 6581 gives most of its low values
// nearly one frequency, so many are drawn within a pixel; of those the one nearest the
// previous is taken, so that a drag there neither jumps to 0 nor sticks, and the point stays
// under the pointer. tolerance: a pixel as a fraction of the axis.
const cutoffTables = [];
function cutoffAt(fraction, previous, tolerance) {
  if (!scope) return previous;
  const table = cutoffTables[mos8580] ??= Float64Array.from({ length: 2048 }, (_, value) => Math.log(Math.max(20, scope.filter_cutoff(mos8580, value)) / 20) / Math.log(1000));
  let best = previous, distance = Infinity;
  for (let value = 0; value < 2048; value++) {
    const off = Math.abs(table[value] - fraction), near = off <= tolerance ? Math.abs(value - previous) / 4096 : 1 + off;
    if (near < distance) { distance = near; best = value; }
  }
  return best;
}

// The chip's filter for the editor's drawing, as the Filter card draws it: on the chip chosen.
const filterChip = {
  hz: (cutoff) => scope ? scope.filter_cutoff(mos8580, cutoff) : 0,
  pick: (fraction, previous, tolerance) => cutoffAt(fraction, previous, tolerance),
  curve(cutoff, resonance, mode, count) {
    if (!scope) return null;
    const at = scope.filter_curve(mos8580, cutoff, resonance, mode, count);
    return Array.from(new Float32Array(scope.memory.buffer, at, count));
  },
};

// What the recording shows the instrument doing that its patch cannot hold, and so neither
// can the export (crates/sid-lab/src/moves.rs): known once the notes are compared.
function movesOf(index) {
  const moves = match?.moves;
  if (!moves) return [];
  const rows = [], lost = ' The export\'s instrument does not have this.';
  const filter = moves.filter.patches.find((entry) => entry[0] === index);
  if (filter) {
    const [, notes, same, moving, absolute, curve] = filter;
    const songMoves = moves.filter.moving > moves.filter.calls * 0.05;
    if (moving && same >= 0.6) {
      const end = curve[curve.length - 1];
      rows.push(['Cutoff', (absolute ? 'from ' + curve[0] + ' to ' + end : (end > 0 ? 'up ' : 'down ') + Math.abs(end) + ' from where it was') + ' in ' + plural(curve.length, 'call') + ' from each note, in ' + Math.round(same * 100) + ' % of ' + plural(notes, 'filtered note') + '.' + lost]);
    } else if (songMoves) rows.push(['Cutoff', 'moves with the song while it plays, not with its notes.' + lost]);
  }
  const ring = moves.rings.find((entry) => entry[0] === index);
  if (ring && ring[3] >= 4) {
    const [, isRing, isSync, , interval, intervalShare, fixed, fixedShare, stopped, gated] = ring;
    const what = [isRing && 'ring modulation', isSync && 'hard sync'].filter(Boolean).join(' and ');
    const by = stopped > 0.5 ? 'by the voice before it, which is stopped: nothing of it is heard'
      : intervalShare >= 0.7 ? 'by the voice before it, ' + (interval === 0 ? 'at the same pitch' : signed(interval) + ' semitones from the note') + ' (' + Math.round(intervalShare * 100) + ' %)'
      : fixedShare >= 0.7 ? 'by the voice before it, at one pitch whatever the note (' + hex(fixed, 4) + ')'
      : gated >= 0.5 ? 'by the voice before it, which plays a part of its own'
      : 'by the voice before it, at changing intervals';
    rows.push(['Modulated', what + ', ' + by + '.' + lost]);
  }
  return rows;
}

const REGISTER = ['frequency low', 'frequency high', 'pulse width low', 'pulse width high', 'control', 'attack, decay', 'sustain, release'];
function meaning(register, value) {
  if (register < 21) {
    const kind = register % 7;
    if (kind === 4) return waveText(value) + (value & 1 ? ', gate on' : ', gate off');
    if (kind === 5) return 'attack ' + span(ATTACK[value >> 4]) + ', decay ' + span(ATTACK[value & 15] * 3);
    if (kind === 6) return 'sustain ' + (value >> 4) + '/15, release ' + span(ATTACK[value & 15] * 3);
    return REGISTER[kind];
  }
  if (register === 23) return 'resonance ' + (value >> 4) + ', filters ' + ([1, 2, 3].filter((v) => value & 1 << v - 1).map((v) => 'voice ' + v).join(', ') || 'no voice');
  if (register === 24) return modeText(value) + ', volume ' + (value & 15);
  return register < 23 ? 'cutoff ' + (register === 21 ? 'low' : 'high') : 'not a register of the chip';
}

const SHOWN_WRITES = 300;
function writesTable(note) {
  const from = frameCycle(frameAt(note[START])), base = note[VOICE] * 7;
  const body = make('tbody');
  let shown = 0, more = 0;
  for (let i = writeAfter(from - 1); i < writeCount && writes[i * 2] <= note[END]; i++) {
    const register = writes[i * 2 + 1] & 255, value = writes[i * 2 + 1] >> 8;
    if (register < base || register > base + 6) continue;
    if (shown++ >= SHOWN_WRITES) { more++; continue; }
    body.append(make('tr', {}, make('td', { textContent: milliseconds(writes[i * 2] - note[START]) }), make('td', { textContent: hex(0xD400 + register, 4) + ' = ' + hex(value) }), make('td', { textContent: meaning(register, value) })));
  }
  const table = make('table', {}, make('thead', {}, make('tr', {}, ...['From the start', 'Write', 'What it sets'].map((textContent) => make('th', { textContent, scope: 'col' })))), body);
  return [make('h3', { textContent: 'Writes to voice ' + (note[VOICE] + 1) }), make('div', { className: 'scroll', tabIndex: 0 }, table), ...(more ? [make('p', { className: 'muted fine', textContent: 'And ' + plural(more, 'more write') + '.' })] : [])];
}

// The instrument the keyboard plays: the one chosen in the list, else the selected note's.
function keysChoose() {
  if (!score) return;
  const index = instrument >= 0 ? instrument : selected >= 0 ? score.notes[selected][PATCH] : -1;
  // An open editor follows the instrument chosen, without taking the focus from the list.
  if (editWindow?.open && index >= 0 && index !== editing) openEditor(index, false);
  if (!keyboard) return;
  keyboard.choose(index, index >= 0 ? score.patches[index].name : '', index >= 0 ? pitch + (transposes.get(index) || 0) : 0);
}

function showNote() {
  keysChoose();
  el.note.replaceChildren();
  if (!score || (selected < 0 && instrument < 0)) {
    el.note.append(make('p', { className: 'muted', textContent: score ? 'Click a note on the timeline, or an instrument in the list. Double-click a note to move to its start.' : 'Notes can be selected once they are found.' }));
    return;
  }
  if (selected < 0) return void el.note.append(...instrumentView(instrument, -1));
  const note = score.notes[selected], root = note[ROOT];
  // The register the MIDI note stands for: where the line meets the box.
  const registers = registersAt(Math.min(note[START] + 1, end)).registers;
  const base = note[VOICE] * 7;
  // At the end of the call that starts it: some players set the frequency after the gate.
  const frame = frameAt(note[START]);
  const frequency = note[TIED] && !note[RESTRUCK] ? registers[base] | registers[base + 1] << 8 : leftWord(frame, base);
  const patch = score.patches[note[PATCH]];
  const pitch = patch ? pitchText(patch, root) : null;
  el.note.append(make('p', { className: 'big', textContent: root < 0 ? 'No MIDI note' : noteName(root) + ' · MIDI ' + root }));
  if (root < 0) el.note.append(make('p', { className: 'muted fine', textContent: frequency ? 'Its pitch is outside the range MIDI has numbers for.' : 'The voice has no frequency set.' }));
  else if (noise[selected]) el.note.append(make('p', { className: 'muted fine', textContent: 'Played with noise: the number comes from the frequency register and is not an audible pitch.' }));
  el.note.append(facts([
    ['Tuning', root < 0 ? '' : note[CENTS] ? signed(note[CENTS]) + ' cents from A = 440 Hz' : 'exact at A = 440 Hz'],
    ['Frequency', hex(frequency, 4) + ', ' + registerHz(frequency).toFixed(1) + ' Hz as it starts'],
    ['Arpeggio', pitch && pitch.keys.length ? pitch.keys.map((key) => key >= 0 && key < 128 ? noteName(key) + ' (' + key + ')' : '?').join(', ') + ': one note in the export, the steps are in the instrument' : ''],
    ['Starts', clock(note[START]) + ', call ' + (frame + 1)],
    ['Lasts', milliseconds(note[END] - note[START])],
    ['Voice', String(note[VOICE] + 1)],
    ['Tied', note[RESTRUCK] ? 'to the note before it: the waveform starts again without a new attack' : note[TIED] ? 'to the note before it: a new pitch without a new attack' : ''],
  ]));
  if (patch) el.note.append(...instrumentView(note[PATCH], root));
  else el.note.append(make('p', { className: 'muted', textContent: 'No instrument identified for this note.' }));
  el.note.append(...writesTable(note));
}

// ---- the registers ----

const rows = [];
let envelopeBars = [];
const scopes = [];        // the voices' canvases, then the filter's
let curve = null;
const LEDS = 16;
function buildRegisters() {
  // 'shown' is the part of the value the row is about, as hex.
  // 'fields' are the numbers in the value that can be held and changed: a click on the
  // words puts a slider for each in their place.
  const row = (where, registers, draw, title, shown, fields) => {
    const it = { registers, draw, shown, fields, hex: make('span', { className: 'hex' }), what: make('span') , last: -1, editor: null };
    it.node = make('div', { className: 'row', title: fields ? title + ' Click the words to hold the value and change it.' : title }, make('span', { className: 'where', textContent: where }), it.hex, it.what);
    if (fields) holdable(it, fields);
    rows.push(it);
    return it.node;
  };
  const holdable = (it, fields) => {
    const what = it.what, free = () => { what.classList.add('holdable'); what.tabIndex = 0; what.setAttribute('role', 'button'); };
    let sliders = [];
    const hold = (quiet) => {
      if (it.editor) return;
      const value = Math.max(0, it.last);
      sliders = fields.map((field) => {
        const slider = make('input', { type: 'range', min: 0, max: field.max, title: field.name });
        slider.value = field.read(value);
        slider.setAttribute('aria-label', field.name);
        slider.addEventListener('input', () => { holds.set(field.key, field.parts(Number(slider.value))); editsChanged(); });
        holds.set(field.key, field.parts(Number(slider.value)));
        return slider;
      });
      const letGo = make('button', { type: 'button', title: 'Let the tune set it again' }, icon('close'));
      letGo.setAttribute('aria-label', 'Let the tune set it again');
      letGo.addEventListener('click', (event) => { event.stopPropagation(); it.release(); });
      it.editor = make('span', { className: 'editor' }, ...sliders, letGo);
      what.replaceChildren(it.editor);
      what.classList.replace('holdable', 'held');
      what.removeAttribute('role');
      what.removeAttribute('tabindex');
      if (quiet === true) return;
      editsChanged();
      sliders[0].focus();
    };
    // Holds the fields at these numbers, as the sliders would: for the filter's curve.
    it.holdAt = (numbers) => {
      hold(true);
      fields.forEach((field, i) => { sliders[i].value = numbers[i]; holds.set(field.key, field.parts(Number(sliders[i].value))); });
      editsChanged();
    };
    it.release = (quiet) => {
      if (!it.editor) return;
      for (const field of fields) holds.delete(field.key);
      it.editor = null;
      what.replaceChildren();
      what.classList.remove('held');
      free();
      if (!quiet) editsChanged();
    };
    // Another chip is shown: its own sliders, where it has them, with what they were at.
    const kept = [null, null, null];
    it.leave = (chip) => {
      kept[chip] = it.editor ? sliders.map((slider) => Number(slider.value)) : null;
      if (!it.editor) return;
      it.editor = null;
      what.replaceChildren();
      what.classList.remove('held');
      free();
    };
    it.enter = (chip) => { if (kept[chip]) it.holdAt(kept[chip]); };
    it.forget = () => kept.fill(null);
    free();
    what.addEventListener('click', () => hold());
    what.addEventListener('keydown', (event) => {
      if (it.editor || (event.key !== 'Enter' && event.key !== ' ')) return;
      event.preventDefault();
      event.stopPropagation();
      hold();
    });
  };
  const bits = (names) => {
    let cells = null;
    return (it, value) => {
      if (!cells) {
        const register = it.registers[0];
        cells = names.map(([bit, name, title, drawing]) => {
          const cell = make('button', { type: 'button', title: title + '. Click to hold it the other way, again to hold it this way, again to let the tune set it.' }, drawing ? icon(drawing, name) : name);
          cell.key = 'bit' + register + '.' + bit;
          cell.addEventListener('click', () => {
            // The first click always changes what is heard: it holds the switch the other way.
            const held = holds.get(cell.key);
            if (!held || cell.second === undefined) cell.second = false;
            if (!held) { holds.set(cell.key, [[register, bit, cell.classList.contains('on') ? 0 : bit]]); }
            else if (!cell.second) { cell.second = true; holds.set(cell.key, [[register, bit, held[0][2] ? 0 : bit]]); }
            else holds.delete(cell.key);
            cell.classList.toggle('held', holds.has(cell.key));
            editsChanged();
          });
          return cell;
        });
        it.release = () => { for (const cell of cells) { holds.delete(cell.key); cell.classList.remove('held'); } };
        it.what.className = 'bits';
        it.what.replaceChildren(...cells);
      }
      names.forEach(([bit], i) => { cells[i].classList.toggle('on', Boolean(value & bit)); cells[i].classList.toggle('held', holds.has(cells[i].key)); });
    };
  };
  // Attack, decay, sustain and release as a drawing with three points to drag: the top of
  // the attack, the end of the decay (down and up for the sustain level) and the end of the
  // release. A drag holds what it moves, with the keys of 'nibbles'. The times are not to
  // scale: each takes as much room as its digit, 0 to 15, since they span 2 ms to 24 s.
  const envelopeGraph = (v, at) => {
    const canvas = make('canvas', { className: 'adsr' }), letGo = make('button', { type: 'button', title: 'Let the tune set the envelope again', hidden: true }, icon('close'));
    canvas.setAttribute('role', 'img');
    letGo.setAttribute('aria-label', 'Let the tune set the envelope again');
    const keys = { a: 'high' + (at + 5), d: 'low' + (at + 5), s: 'high' + (at + 6), r: 'low' + (at + 6) };
    const PAD = 8, TOP = 22, BOTTOM = 6, HELD = 0.16;
    // Where the points are, from the digits and the canvas's size.
    const points = (a, d, s, r, w, h) => {
      const room = (w - 2 * PAD) * (1 - HELD) / 3, y = (level) => TOP + (1 - level / 15) * (h - TOP - BOTTOM);
      const top = PAD + a / 15 * room, down = top + d / 15 * room, off = down + (w - 2 * PAD) * HELD;
      return { room, start: [PAD, y(0)], top: [top, y(15)], down: [down, y(s)], off: [off, y(s)], end: [off + r / 15 * room, y(0)] };
    };
    let digits = [0, 0, 0, 0];
    const it = { registers: [at + 5, at + 6], hex: make('span'), last: -1, graph: true, node: make('div', { className: 'graph', title: 'Attack and decay in ' + hex(0xD400 + at + 5, 4) + ', sustain and release in ' + hex(0xD400 + at + 6, 4) + '. Drag a point to hold it: the top of the attack, the end of the decay (up and down for the sustain level) or the end of the release.' }, canvas, letGo) };
    it.draw = (same, value) => {
      const ad = value & 255, sr = value >> 8;
      digits = [ad >> 4, ad & 15, sr >> 4, sr & 15];
      const [g, w, h] = surface(canvas), p = points(...digits, w, h), color = style['--v' + (v + 1)];
      g.fillStyle = style['--border'];
      g.fillRect(0, Math.round(p.start[1]), w, 1);
      g.strokeStyle = color; g.lineWidth = 2; g.lineJoin = 'round';
      g.beginPath();
      for (const [x, y] of [p.start, p.top, p.down, p.off, p.end]) g.lineTo(x, y);
      g.stroke();
      for (const [point, held] of [[p.top, holds.has(keys.a)], [p.down, holds.has(keys.d) || holds.has(keys.s)], [p.end, holds.has(keys.r)]]) {
        g.fillStyle = held ? style['--warn'] : color;
        g.beginPath(); g.arc(point[0], point[1], 4, 0, 2 * Math.PI); g.fill();
      }
      g.fillStyle = style['--text'];
      g.fillText('A ' + span(ATTACK[digits[0]]) + '  D ' + span(ATTACK[digits[1]] * 3) + '  S ' + digits[2] + '/15  R ' + span(ATTACK[digits[3]] * 3), 4, 9);
      // What the page is told, after the drawings: see drawRegisters.
      it.told = () => {
        it.told = null;
        canvas.setAttribute('aria-label', 'Envelope of voice ' + (v + 1) + ': ' + envelopeText(ad, sr));
        letGo.hidden = !Object.values(keys).some((key) => holds.has(key));
      };
      if (!registersDrawing) it.told();
    };
    it.release = (quiet) => { for (const key of Object.values(keys)) holds.delete(key); if (quiet !== true) editsChanged(); };
    letGo.addEventListener('click', () => it.release());
    let grabbed = '';
    const digit = (value) => Math.max(0, Math.min(15, Math.round(value)));
    const drag = (event) => {
      const box = canvas.getBoundingClientRect(), x = event.clientX - box.left, y = event.clientY - box.top, p = points(...digits, box.width, box.height);
      if (!grabbed) grabbed = [['top', p.top], ['down', p.down], ['end', p.end]].map(([name, [px, py]]) => [name, Math.hypot(px - x, py - y)]).sort((one, other) => one[1] - other[1])[0][0];
      if (grabbed === 'top') holds.set(keys.a, [[at + 5, 0xF0, digit((x - PAD) / p.room * 15) << 4]]);
      else if (grabbed === 'end') holds.set(keys.r, [[at + 6, 0x0F, digit((x - p.off[0]) / p.room * 15)]]);
      else {
        holds.set(keys.d, [[at + 5, 0x0F, digit((x - p.top[0]) / p.room * 15)]]);
        holds.set(keys.s, [[at + 6, 0xF0, digit((1 - (y - TOP) / (box.height - TOP - BOTTOM)) * 15) << 4]]);
      }
      editsChanged();
    };
    canvas.addEventListener('pointerdown', (event) => { if (event.button || !end) return; canvas.setPointerCapture(event.pointerId); event.preventDefault(); grabbed = ''; drag(event); });
    canvas.addEventListener('pointermove', (event) => { if (canvas.hasPointerCapture(event.pointerId)) drag(event); });
    rows.push(it);
    return it.node;
  };
  const text = (words) => (it, value) => { if (it.editor) it.editor.title = words(value); else it.what.textContent = words(value); };
  const nibbles = (register, high, low) => [
    { key: 'high' + register, name: high, max: 15, read: (value) => value >> 4, parts: (n) => [[register, 0xF0, n << 4]] },
    { key: 'low' + register, name: low, max: 15, read: (value) => value & 15, parts: (n) => [[register, 0x0F, n]] }];
  for (let v = 0; v < 3; v++) {
    const at = v * 7, address = (register) => hex(0xD400 + at + register, 4);
    const swatch = make('i', { className: 'swatch' });
    swatch.style.background = 'var(--v' + (v + 1) + ')';
    // The level of the envelope inside the chip, as a row of lamps.
    const leds = make('span', { className: 'leds', title: 'The level of the envelope inside the chip: how loud the voice is now, before the filter and the volume.' }, ...Array.from({ length: LEDS }, () => make('i')));
    leds.setAttribute('role', 'img');
    leds.style.setProperty('--color', 'var(--v' + (v + 1) + ')');
    leds.lit = 0;
    envelopeBars.push(leds);
    const mute = make('button', { type: 'button', className: 'mute', title: 'Mute: leaves voice ' + (v + 1) + ' out of the sound. It still syncs and modulates the next voice.', voice: v }, icon('sound'), icon('silent'));
    mute.setAttribute('aria-label', 'Mute voice ' + (v + 1));
    mute.setAttribute('aria-pressed', 'false');
    mute.addEventListener('click', () => { mutedVoices ^= 1 << v; mutesChanged(); });
    el.registers.append(make('div', {}, make('h3', {}, swatch, 'Voice ' + (v + 1), leds, mute),
      row(address(0) + '/' + (at + 1).toString(16).toUpperCase().padStart(2, '0'), [at, at + 1], text((value) => {
        if (value < 137) return value ? registerHz(value).toFixed(1) + ' Hz' : 'no frequency';
        const midi = registerMidi(value), near = Math.round(midi);
        return noteName(near) + ' (' + near + ') ' + signed(Math.round((midi - near) * 100)) + ' c, ' + registerHz(value).toFixed(1) + ' Hz';
      }), 'Frequency, 16 bits: the pitch. In brackets the MIDI note, then how many cents it is off.'),
      row(address(2) + '/' + (at + 3).toString(16).toUpperCase().padStart(2, '0'), [at + 2, at + 3], text((value) => 'pulse width ' + ((value & 0xFFF) / 40.95).toFixed(0) + ' %'), 'Pulse width, 12 bits. Heard with the pulse waveform only.', undefined,
        [{ key: 'pulse' + v, name: 'Pulse width', max: 4095, read: (value) => value & 0xFFF, parts: (n) => [[at + 2, 0xFF, n & 255], [at + 3, 0x0F, n >> 8]] }]),
      row(address(4), [at + 4], bits([[0x80, 'noise', 'Noise waveform', 'noise'], [0x40, 'pulse', 'Pulse waveform', 'pulse'], [0x20, 'sawtooth', 'Sawtooth waveform', 'saw'], [0x10, 'triangle', 'Triangle waveform', 'triangle'], [0x08, 'test', 'Holds the oscillator still'], [0x04, 'ring', 'Ring modulation by voice ' + [3, 1, 2][v] + ', heard on the triangle'], [0x02, 'sync', 'Restarted by voice ' + [3, 1, 2][v] + ' (hard sync)'], [0x01, 'gate', 'On: attack, decay and sustain. Off: release']]), 'Control: eight switches.'),
      envelopeGraph(v, at)));
  }
  curve = make('canvas', { className: 'curve' });
  curve.setAttribute('role', 'img');
  el.filterCurve.append(curve);
  el.filterRows.append(
    row('$D415/16', [21, 22], text((value) => 'cutoff ' + ((value & 7) | (value >> 8) << 3) + ' of 2047'), 'Cutoff, 11 bits: the low three in $D415, the rest in $D416.', (value) => hex((value & 7) | (value >> 8) << 3, 3).slice(1),
      [{ key: 'cutoff', name: 'Cutoff', max: 2047, read: (value) => (value & 7) | (value >> 8) << 3, parts: (n) => [[21, 0x07, n & 7], [22, 0xFF, n >> 3]] }]),
    row('$D417', [23], bits([[0x01, 'voice 1', 'Voice 1 goes through the filter'], [0x02, 'voice 2', 'Voice 2 goes through the filter'], [0x04, 'voice 3', 'Voice 3 goes through the filter'], [0x08, 'ext', 'The external input goes through the filter']]), 'Which voices go through the filter; the high digit is the resonance.'),
    row('resonance', [23], text((value) => (value >> 4) + ' of 15'), 'The high digit of $D417.', (value) => (value >> 4).toString(16).toUpperCase(), nibbles(23, 'Resonance', '').slice(0, 1)),
    row('$D418', [24], bits([[0x10, 'low-pass', 'Low-pass output', 'low-pass'], [0x20, 'band-pass', 'Band-pass output', 'band-pass'], [0x40, 'high-pass', 'High-pass output', 'high-pass'], [0x80, '3 off', 'Voice 3 is silent unless it goes through the filter']]), 'Filter outputs in the high digit, volume in the low.'),
    row('volume', [24], text((value) => (value & 15) + ' of 15'), 'The low digit of $D418.', (value) => (value & 15).toString(16).toUpperCase(), nibbles(24, '', 'Volume').slice(1)));
  ['Voice 1', 'Voice 2', 'Voice 3', 'Filter output'].forEach((name, trace) => {
    const canvas = make('canvas'), swatch = make('i', { className: 'swatch' });
    swatch.style.background = 'var(' + (trace < 3 ? '--v' + (trace + 1) : '--accent-2') + ')';
    canvas.setAttribute('role', 'img');
    canvas.setAttribute('aria-label', 'Waveform: ' + name);
    scopes.push(canvas);
    const row = make('div', {}, make('h3', {}, swatch, name), canvas);
    if (trace < 3) {
      const mute = make('button', { type: 'button', className: 'mute', title: 'Mute: leaves voice ' + (trace + 1) + ' out of the sound. It still syncs and modulates the next voice.', voice: trace }, icon('sound'), icon('silent'));
      mute.setAttribute('aria-label', 'Mute voice ' + (trace + 1));
      mute.setAttribute('aria-pressed', 'false');
      mute.addEventListener('click', () => { mutedVoices ^= 1 << trace; mutesChanged(); });
      row.append(mute);
    }
    el.waveforms.append(row);
  });
}
buildRegisters();

// A drag in the filter's curve holds the cutoff (left and right) and the resonance (up and
// down), as their sliders do. The cutoff is the one drawn under the pointer (cutoffAt).
{
  const cutoffRow = rows.find((it) => it.fields && it.registers[0] === 21), resonanceRow = rows.find((it) => it.fields && it.registers[0] === 23);
  let last = 0;
  const drag = (event) => {
    if (!scope || !end) return;
    const box = curve.getBoundingClientRect();
    last = cutoffAt(Math.max(0, Math.min(1, (event.clientX - box.left) / box.width)), last, 1.5 / box.width);
    cutoffRow.holdAt([last]);
    resonanceRow.holdAt([Math.round(15 * Math.max(0, Math.min(1, 1 - (event.clientY - box.top) / box.height)))]);
  };
  curve.title = 'Drag to hold the filter: left and right for the cutoff, up and down for the resonance. The curve is for a quiet signal: on the 6581 a loud one moves the cutoff.';
  el.filterFree.addEventListener('click', () => {
    cutoffRow.release(true);
    resonanceRow.release(true);
    for (const key of FILTER_HOLDS) holds.delete(key);
    editsChanged();
  });
  // With no output on, or no voice going through, a drag would change nothing one hears:
  // then the low-pass output is held on, or all three voices are sent through.
  const defaults = () => {
    const registers = heardRegisters(registersAt(position()).registers);
    if (!(registers[24] & 0x70)) holds.set('bit24.16', [[24, 0x10, 0x10]]);
    if (!(registers[23] & 7)) for (const bit of [1, 2, 4]) holds.set('bit23.' + bit, [[23, bit, bit]]);
  };
  curve.addEventListener('pointerdown', (event) => {
    if (event.button || !scope || !end) return;
    curve.setPointerCapture(event.pointerId);
    event.preventDefault();
    const registers = heardRegisters(registersAt(position()).registers);
    last = registers[22] << 3 | registers[21] & 7;
    defaults();
    drag(event);
  });
  curve.addEventListener('pointermove', (event) => { if (curve.hasPointerCapture(event.pointerId)) drag(event); });
}

// With 'keys', the keyboard's chip while it sounds, in place of the tune's.
let registersDrawing = false;
function drawRegisters(cycle, keys) {
  registersDrawing = true;
  const { registers: told, lit } = keys ? { registers: keys.registers, lit: new Uint8Array(25) } : registersAt(cycle);
  const registers = keys ? told : heardRegisters(told, cycle);
  el.regTime.textContent = keys ? 'the keyboard' : clock(cycle);
  el.regTime.classList.toggle('keys', Boolean(keys));
  // The drawings first, and what they tell the page after all of them: text drawn on a
  // canvas after the page has changed has Firefox work out the page's styles on the spot,
  // 2 ms a drawing in a tune with thousands of instruments in its list.
  for (const drawn of [true, false]) {
    for (const it of rows) {
      if (Boolean(it.graph) !== drawn) continue;
      const [low, high] = it.registers;
      const value = high === undefined ? registers[low] : registers[low] | registers[high] << 8;
      if (value !== it.last) {
        it.last = value;
        if (!drawn) it.hex.textContent = it.shown ? it.shown(value) : hex(value, high === undefined ? 2 : 4).slice(1);
        it.draw(it, value);
      }
      if (drawn) continue;
      it.node.classList.toggle('lit', Boolean(lit[low] || (high !== undefined && lit[high])));
      it.node.classList.toggle('changed', registers[low] !== told[low] || (high !== undefined && registers[high] !== told[high]));
    }
  }
  for (const it of rows) {
    if (!it.graph) continue;
    const [low, high] = it.registers;
    it.told?.();
    it.node.classList.toggle('lit', Boolean(lit[low] || lit[high]));
    it.node.classList.toggle('changed', registers[low] !== told[low] || registers[high] !== told[high]);
  }
  registersDrawing = false;
  envelopeBars.forEach((bar, voice) => {
    const lit = Math.ceil(Math.max(0, keys ? keys.envelopes[voice] : envelopeAt(voice, cycle)) / 255 * LEDS), silent = !keys && Boolean((mutedAt(cycle) || 0) >> voice & 1);
    if (silent !== bar.silent) { bar.silent = silent; bar.classList.toggle('silent', silent); }
    if (lit === bar.lit) return;
    for (let i = Math.min(lit, bar.lit); i < Math.max(lit, bar.lit); i++) bar.children[i].classList.toggle('on', i < lit);
    bar.lit = lit;
  });
}

// ---- the waveforms and the filter's curve ----

const SCOPE_STEP = 16;                       // cycles from one point to the next
const SCOPE_POINTS = Math.round(CLOCK * 0.025 / SCOPE_STEP);
const SCOPE_SLACK = Math.round(CLOCK * 0.012 / SCOPE_STEP);   // to find where a wave starts
const TRACES = 4;

// A saved state by its number, from the pieces the worker sent.
function stateAt(chip, index) {
  for (const blobs of states[chip]) {
    const count = blobs.length / stateSize;
    if (index < count) return blobs.subarray(index * stateSize, (index + 1) * stateSize);
    index -= count;
  }
  return null;
}

// What the chip needs to run again from the last saved state before the position, or null if
// that is not known yet.
function scopeJob(now) {
  const points = SCOPE_POINTS + SCOPE_SLACK, length = points * SCOPE_STEP;
  const from = Math.floor(Math.max(0, Math.min(now, end - length)));
  if (!stateSize || end < length) return null;
  const index = Math.floor(from / interval), state = stateAt(mos8580, index);
  if (!state) return null;
  const a = writeAfter(index * interval - 1), b = writeAfter(from + length);
  let played = new Uint8Array(writes.buffer, writes.byteOffset + a * 8, (b - a) * 8);
  if (changed()) {
    // As the audio thread does it: what is changed is written over the saved state, then
    // every write goes through the changes.
    const start = index * interval, shadow = registersAt(Math.max(0, start - 1)).registers.slice(), out = [];
    let at = Math.max(0, after(shifts.length / 4, (k) => shifts[k * 4], start) - 1) * 4;
    const by = [shifts[at + 1], shifts[at + 2], shifts[at + 3]];
    for (let r = 0; r < 25; r++) if (edited(shadow, r, edit, by) !== shadow[r]) out.push(start, r | edited(shadow, r, edit, by) << 8);
    for (let i = a; i < b; i++) {
      const cycle = writes[i * 2], word = writes[i * 2 + 1], r = word & 255;
      // A voice that goes over to an instrument with another transposition: its frequency again.
      for (; at + 4 < shifts.length && shifts[at + 4] <= cycle; at += 4) {
        for (let v = 0; v < 3; v++) {
          if (shifts[at + 5 + v] === by[v]) continue;
          by[v] = shifts[at + 5 + v];
          out.push(shifts[at + 4], v * 7 | edited(shadow, v * 7, edit, by) << 8, shifts[at + 4], v * 7 + 1 | edited(shadow, v * 7 + 1, edit, by) << 8);
        }
      }
      if (r >= 25) { out.push(cycle, word); continue; }
      shadow[r] = word >> 8;
      const low = r - r % 7;
      if (r < 21 && r % 7 < 2) out.push(cycle, low | edited(shadow, low, edit, by) << 8, cycle, low + 1 | edited(shadow, low + 1, edit, by) << 8);
      else out.push(cycle, r | edited(shadow, r, edit, by) << 8);
    }
    played = new Uint8Array(Uint32Array.from(out).buffer);
  }
  const input = new Uint8Array(stateSize + played.length);
  input.set(state);
  input.set(played, stateSize);
  return { input, state: stateSize, from, step: SCOPE_STEP, points, traces: TRACES, muted: mutedAt(from), clock: CLOCK };
}

// Run by a worker of the page's own, so that the page does not wait for it. It is asked one
// thing at a time, and kept from tune to tune.
let scopeWorker = null, scopeAsked = null, scopeAgain = false, scopeFailed = false;
function askScope(job, silent) {
  if (!scopeWorker) {
    scopeWorker = new Worker('lab-worker.js?v=' + VERSION);
    const answered = (levels) => {
      const asked = scopeAsked;
      scopeAsked = null;
      if (asked.opening === opening && inView.has(el.waveforms)) paintScopes(levels, asked.silent);
      if (scopeAgain) dirty = true;
      scopeAgain = false;
    };
    const failed = () => { scopeWorker.terminate(); scopeFailed = true; answered(null); };
    scopeWorker.onmessage = ({ data }) => data.type === 'scope' ? answered(data.levels) : failed();
    scopeWorker.onerror = failed;
    job.module = module;
  }
  scopeAsked = { opening, silent };
  scopeWorker.postMessage(job, [(job.input || job.held).buffer]);
}

// What is scrolled out of the window is not drawn, and the chip not run for it.
const inView = new Set();
const watch = new IntersectionObserver((entries) => {
  for (const { target, isIntersecting } of entries) if (isIntersecting) inView.add(target); else inView.delete(target);
  dirty = true;
});
watch.observe(el.waveforms);
watch.observe($('grainsMap'));
watch.observe(grainFilter.curve);
watch.observe(el.registers);
watch.observe(el.filterRows);
watch.observe(curve);
watch.observe(el.mix);

// The voices' waveforms are under the bar, closed until asked for: closed, they are not
// in view, so nothing is drawn and the chip is not run for them.
function showScopes(on) {
  const card = $('scopeCard');
  if (card.hidden === !on) return;
  card.hidden = !on;
  $('scopes').setAttribute('aria-expanded', String(on));
  dirty = true;
}
$('scopes').addEventListener('click', () => showScopes($('scopeCard').hidden));
// It stays open through clicks elsewhere: the timeline sets the position it shows.
$('scopesClose').addEventListener('click', () => { showScopes(false); $('scopes').focus(); });
document.addEventListener('keydown', (event) => {
  if (event.key !== 'Escape' || $('scopeCard').hidden) return;
  showScopes(false);
  $('scopes').focus();
});

// The whole sound's spectrum as it is now: a bar for each sixth of an octave from 40 Hz to
// 16 kHz, and a mark that stays a while where each bar was highest. Drawn only while its
// panel is open.
const SPECTRUM_LOW = 40, SPECTRUM_HIGH = 16000, SPECTRUM_BARS = 52;
let spectrumDrawn = 0, bins = null, spectrumFlat = false;
const peaks = new Float32Array(SPECTRUM_BARS);
function drawSpectrum() {
  const canvas = $('spectrum');
  // The keyboard's sound while it sounds, else the tune's.
  const keys = live ? keyboard?.sound() : null, on = playing || grains || Boolean(keys), measure = keys ? keys.spectrum : spectrum;
  if ($('scopeCard').hidden || (!on && spectrumFlat)) return;
  if (on && performance.now() - spectrumDrawn < 30) return;
  spectrumDrawn = performance.now();
  const [g, w, h] = surface(canvas);
  spectrumFlat = !on;
  if (!on || !measure) {
    peaks.fill(0);
    g.fillStyle = style['--muted'];
    g.textAlign = 'center';
    g.fillText('Shown while sound plays', w / 2, h / 2 + 5);
    g.textAlign = 'left';
    return;
  }
  bins ??= new Uint8Array(measure.frequencyBinCount);
  measure.getByteFrequencyData(bins);
  const perBin = (keys ? keys.rate : context.sampleRate) / measure.fftSize, ratio = Math.log(SPECTRUM_HIGH / SPECTRUM_LOW);
  const binAt = (share) => SPECTRUM_LOW * Math.exp(ratio * share) / perBin;
  const top = 14, room = h - top, wide = w / SPECTRUM_BARS;
  // Whose sound a bar is: each voice's share of it, from where its pitch and overtones lie
  // and how strong they are for its waveform and envelope, spread a little to the bars beside
  // them as the measured spectrum is. Known from the registers, since the sound is one mix.
  const shares = new Float32Array(SPECTRUM_BARS * 3);
  const now = position(), registers = keys ? live.registers : heardRegisters(registersAt(now).registers, now), silent = keys ? 0 : mutedAt(now) || 0;
  const place = (hz) => Math.log(hz / SPECTRUM_LOW) / ratio * SPECTRUM_BARS;
  const pitches = [];
  for (let v = 0; v < 3; v++) {
    const control = registers[v * 7 + 4], hz = registerHz(registers[v * 7] | registers[v * 7 + 1] << 8), level = keys ? live.envelopes[v] : envelopeAt(v, now);
    // Sounding: its envelope is up, or where that is not known yet, its gate is on.
    const loud = level < 0 ? control & 1 : level / 255;
    if (silent >> v & 1 || !(control & 0xF0) || control & 8 || hz < 1 || loud < 0.02) continue;
    if (control & 0x80) {
      // Noise has no overtones: it is everywhere, a little.
      for (let bar = 0; bar < SPECTRUM_BARS; bar++) shares[bar * 3 + v] += loud * 0.03;
      continue;
    }
    pitches.push([v, hz]);
    const triangle = (control & 0xF0) === 0x10;
    for (let k = 1; hz * k < SPECTRUM_HIGH; k += triangle ? 2 : 1) {
      const at = place(hz * k), strength = loud / (triangle ? k * k : k);
      for (let bar = Math.max(0, Math.floor(at - 1.5)); bar <= Math.min(SPECTRUM_BARS - 1, Math.floor(at + 1.5)); bar++) {
        shares[bar * 3 + v] += strength * Math.max(0, 1 - Math.abs(bar + 0.5 - at) / 1.5);
      }
    }
  }
  for (let bar = 0; bar < SPECTRUM_BARS; bar++) {
    // The loudest of the bins a bar covers; between two bins, the nearer one.
    const from = Math.round(binAt(bar / SPECTRUM_BARS)), to = Math.max(from, Math.ceil(binAt((bar + 1) / SPECTRUM_BARS)) - 1);
    let most = 0;
    for (let bin = Math.max(0, from); bin <= Math.min(bins.length - 1, to); bin++) most = Math.max(most, bins[bin]);
    const level = most / 255;
    peaks[bar] = Math.max(level, peaks[bar] - 0.012);
    const x0 = Math.round(bar * wide), x1 = Math.round((bar + 1) * wide) - 1, across = Math.max(1, x1 - x0), tall = level * room;
    const all = shares[bar * 3] + shares[bar * 3 + 1] + shares[bar * 3 + 2];
    if (all < 0.002) {
      g.fillStyle = style['--muted']; g.globalAlpha = 0.45;
      g.fillRect(x0, h - tall, across, tall);
    } else {
      // Stacked by share, voice 1 at the bottom.
      g.globalAlpha = 0.85;
      let base = h;
      for (let v = 0; v < 3; v++) {
        const part = tall * shares[bar * 3 + v] / all;
        if (part <= 0) continue;
        g.fillStyle = style['--v' + (v + 1)];
        g.fillRect(x0, base - part, across, part);
        base -= part;
      }
    }
    g.globalAlpha = 1;
    g.fillStyle = style['--muted'];
    if (peaks[bar] > 0.02) g.fillRect(x0, Math.round(h - peaks[bar] * room), across, 1.5);
  }
  // Each voice's own pitch, where it is to the hertz.
  for (const [v, hz] of pitches) {
    const xx = Math.log(hz / SPECTRUM_LOW) / ratio * w;
    if (xx < 0 || xx > w) continue;
    g.fillStyle = style['--v' + (v + 1)];
    g.beginPath(); g.moveTo(xx - 4, h); g.lineTo(xx + 4, h); g.lineTo(xx, h - 6); g.fill();
  }
}

let scopesDrawn = 0;
function drawScopes(now) {
  if (!inView.has(el.waveforms)) return;
  if (scopeAsked) { scopeAgain = true; return; }
  // Thirty times a second is enough for the eye, and this runs the chip for a tenth of one.
  if ((playing || live) && performance.now() - scopesDrawn < 30) return;
  scopesDrawn = performance.now();
  // The keyboard's chip while it sounds, known by its registers and envelope levels.
  if (live && !scopeFailed) {
    const held = new Uint8Array(28);
    held.set(live.registers);
    held.set(live.envelopes, 25);
    return askScope({ held, mos8580, step: SCOPE_STEP, points: SCOPE_POINTS + SCOPE_SLACK, traces: TRACES }, 0);
  }
  const job = scopeFailed ? null : scopeJob(now);
  if (job) askScope(job, mutedAt(now)); else paintScopes(null, 0);
}

function paintScopes(levels, silent) {
  scopes.forEach((canvas, trace) => {
    const [g, w, h] = surface(canvas);
    g.fillStyle = style['--border'];
    g.fillRect(0, Math.round(h / 2), w, 1);
    if (!levels) {
      g.fillStyle = style['--muted'];
      return void g.fillText(scopeFailed ? 'not available' : 'not known yet', 6, 12);
    }
    const level = (point) => levels[point * TRACES + trace];
    // While it plays, from where the wave rises through the middle, so that it stands still.
    let first = 0;
    if (playing || live) {
      for (let i = 1; i < SCOPE_SLACK; i++) if (level(i - 1) < 0 && level(i) >= 0) { first = i; break; }
    }
    let most = 1;
    if (trace === 3) for (let i = 0; i < SCOPE_POINTS; i++) most = Math.max(most, Math.abs(level(first + i)));
    g.strokeStyle = style[trace < 3 ? '--v' + (trace + 1) : '--accent-2'];
    g.globalAlpha = trace < 3 && silent >> trace & 1 ? 0.35 : 1;
    g.lineWidth = 1.5;
    g.beginPath();
    for (let i = 0; i < SCOPE_POINTS; i++) g.lineTo(i / (SCOPE_POINTS - 1) * w, h / 2 - level(first + i) / most * (h / 2 - 4));
    g.stroke();
    g.globalAlpha = 1;
  });
}

// The whole sound, beside the time: what the worklet has just played, read back from the
// audio graph. Running the chip for it here too took a tenth of the page's time.
const MIX_SECONDS = 0.025;
let mixDrawn = 0, mixPeak = 0, mixFlat = false, samples = null;
function drawMix() {
  // The keyboard's sound while it sounds, else the tune's.
  const keys = live ? keyboard?.sound() : null, on = playing || grains || Boolean(keys), measure = keys ? keys.wave : analyser;
  if (!inView.has(el.mix) || (!on && mixFlat)) return;
  if (on && performance.now() - mixDrawn < 30) return;
  mixDrawn = performance.now();
  const [g, w, h] = surface(el.mix);
  g.fillStyle = style['--border'];
  g.fillRect(0, Math.round(h / 2), w, 1);
  mixFlat = !on;
  if (!on || !measure) return;
  samples ??= new Float32Array(measure.fftSize);
  measure.getFloatTimeDomainData(samples);
  const count = Math.min(samples.length - 1, Math.round((keys ? keys.rate : context.sampleRate) * MIX_SECONDS)), slack = samples.length - count;
  // From the rise after the lowest point, so that it stands as still as three voices let it.
  let lowest = 0, first = 0, peak = 0;
  for (let i = 1; i < slack; i++) if (samples[i] < samples[lowest]) lowest = i;
  for (let i = lowest + 1; i < slack; i++) if (samples[i] >= 0) { first = i; break; }
  for (let i = 0; i < count; i++) peak = Math.max(peak, Math.abs(samples[first + i]));
  // The scale follows the loud parts and lets go slowly, so quiet looks quiet.
  mixPeak = Math.max(peak, mixPeak * 0.995, 0.01);
  g.strokeStyle = style['--accent-2'];
  g.lineWidth = 1.5;
  g.beginPath();
  for (let i = 0; i < count; i += 2) g.lineTo(i / (count - 1) * w, h / 2 - samples[first + i] / mixPeak * (h / 2 - 3));
  g.stroke();
}

// Only when something it shows has changed, and while it plays thirty times a second at most.
let curveShows = '', curveDrawn = 0;
function drawCurve(registers) {
  const shows = [...registers.slice(21, 25), mos8580, Boolean(scope), devicePixelRatio].join();
  if (shows === curveShows || (playing && performance.now() - curveDrawn < 30)) return;
  curveShows = shows;
  curveDrawn = performance.now();
  const cutoff = registers[22] << 3 | registers[21] & 7, resonance = registers[23] >> 4, mode = registers[24] & 0x70;
  const routed = [1, 2, 3].some((voice) => registers[23] & 1 << voice - 1);
  curve.setAttribute('aria-label', "The filter's curve: " + paintCurve(curve, cutoff, resonance, mode, !routed, routed ? '' : 'no voice goes through'));
}
// A filter's curve on the chip chosen, for a quiet signal, with what it is in words at the
// top; 'other' in their place when it says something (the curve is then not what is heard
// and is drawn faint, as with 'faint'). Returns the words.
function paintCurve(canvas, cutoff, resonance, mode, faint, other) {
  const [g, w, h] = surface(canvas);
  const TOP = 24, BOTTOM = -48, LOW = 20, HIGH = 20000;
  const x = (hz) => Math.log(hz / LOW) / Math.log(HIGH / LOW) * w, y = (db) => (TOP - db) / (TOP - BOTTOM) * h;
  g.fillStyle = style['--grid'];
  for (const hz of [100, 1000, 10000]) g.fillRect(Math.round(x(hz)), 0, 1, h);
  g.fillStyle = style['--border'];
  g.fillRect(0, Math.round(y(0)), w, 1);
  g.fillStyle = style['--muted'];
  for (const [hz, name] of [[100, '100'], [1000, '1k'], [10000, '10k']]) g.fillText(name, x(hz) + 3, h - 7);
  g.fillText('0 dB', 3, y(0) - 7);
  if (!scope) return '';
  const hz = scope.filter_cutoff(mos8580, cutoff);
  const set = !mode ? 'no output chosen' : modeText(mode) + ', ' + (hz < 1000 ? hz.toFixed(0) + ' Hz' : (hz / 1000).toFixed(1) + ' kHz');
  const words = canvas === curve ? set + (other ? ', ' + other : '') : other || set;
  g.globalAlpha = mode && !faint && (canvas === curve || !other) ? 1 : 0.4;
  if (mode) {
    const count = Math.max(2, Math.min(Math.round(w), 1000));
    const at = scope.filter_curve(mos8580, cutoff, resonance, mode, count);   // first: it may grow the memory
    const gains = new Float32Array(scope.memory.buffer, at, count);
    g.strokeStyle = style['--accent-2'];
    g.lineWidth = 2;
    g.beginPath();
    gains.forEach((gain, i) => g.lineTo(i / (count - 1) * w, y(gain)));
    g.stroke();
    g.setLineDash([3, 3]); g.lineWidth = 1; g.strokeStyle = style['--text'];
    g.beginPath(); g.moveTo(x(hz), 16); g.lineTo(x(hz), h); g.stroke();
    g.setLineDash([]);
  }
  g.globalAlpha = 1;
  g.fillStyle = style['--text'];
  g.fillText(words, 4, 9);
  return words;
}
// ---- the timeline ----

const GUTTER = 52;
const RULER = 24;
const LANES = [
  { key: 'envelope', title: 'Envelopes', height: 52 },
  { key: 'pulse', title: 'Pulse width', height: 52 },
  { key: 'cutoff', title: 'Filter cutoff', height: 52 },
  { key: 'volume', title: 'Volume', height: 40 },
  { key: 'cpu', title: 'CPU time in the player', height: 40 },
  { key: 'writes', title: 'Register writes', height: 64 },
];
let view = [0, 10 * CLOCK];
let following = true;
let byVoice = false;
let selected = -1, instrument = -1;
let selecting = null;         // a range being drawn on the ruler
let dirty = true, overviewDirty = true;
let style = {};
let hits = [];                // the notes drawn last: [x0, y0, x1, y1, index]

function readStyle() {
  const css = getComputedStyle(document.documentElement);
  style = new Proxy({}, { get: (known, name) => known[name] ??= css.getPropertyValue(name).trim() });
}
readStyle();
document.addEventListener('themechange', () => {
  readStyle();
  mixFlat = false;
  spectrumFlat = false;
  curveShows = '';
  grainFilter.shows = '';
  for (const it of rows) if (it.graph) it.last = -1;
  overviewDirty = dirty = true;
});

// Sizes are kept: asking for one after the page's text has changed makes the browser lay the
// page out on the spot, once for every canvas drawn.
const sizes = new Map();
const sized = new ResizeObserver((entries) => {
  for (const { target } of entries) sizes.set(target, [target.clientWidth, target.clientHeight]);
  mixFlat = false; curveShows = '';
  for (const it of rows) if (it.graph) it.last = -1;
  overviewDirty = dirty = true;
});

// The canvas in CSS pixels, at the screen's resolution.
function surface(canvas) {
  // Asked once. A canvas that is not shown has no size, and asking again at every drawing
  // lays the page out each time: 0.8 s a time in a tune with 4,000 instruments in its list.
  // The observer tells when it gets one.
  if (!sizes.has(canvas)) { sizes.set(canvas, [canvas.clientWidth, canvas.clientHeight]); sized.observe(canvas); }
  const [w, h] = sizes.get(canvas);
  const dpr = devicePixelRatio;
  if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    canvas.lettered = '';
  }
  const g = canvas.getContext('2d');
  g.setTransform(dpr, 0, 0, dpr, 0, 0);
  g.clearRect(0, 0, w, h);
  // The font is set when it changes, and a new size forgets it. Setting it has Firefox work
  // out the page's styles on the spot, 2 ms a canvas after the text of a long page changed.
  const font = '11px ' + style['--mono'];
  if (canvas.lettered !== font) g.font = canvas.lettered = font;
  g.textBaseline = 'middle';
  return [g, w, h];
}

// A note's MIDI number as its instrument is transposed: where the timeline has it.
const shiftOf = (note) => transposes.get(note[PATCH]) || 0;
const heardRoot = (note) => note[ROOT] < 0 ? -1 : note[ROOT] + shiftOf(note);
const noteColor = (note) => style[byVoice ? '--v' + (note[VOICE] + 1) : colorName(note[PATCH])];

// The lowest and highest MIDI note to make room for.
function pitchRange() {
  if (!score) return [28, 96];
  if (!score.range) {
    let low = 127, high = 0;
    for (const note of score.notes) if (note[ROOT] >= 0) { low = Math.min(low, heardRoot(note)); high = Math.max(high, heardRoot(note)); }
    if (low > high) [low, high] = [48, 72];
    low -= 3; high += 4;
    if (high - low < 24) { const more = Math.ceil((24 - high + low) / 2); low -= more; high += more; }
    score.range = [low, high];
  }
  return score.range;
}

// On a phone the two lowest lanes are left out until they are asked for: they are laid out
// below the canvas, where nothing of them shows.
const narrow = matchMedia('(max-width: 640px)');
let fewLanes = narrow.matches;
narrow.addEventListener('change', () => { fewLanes = narrow.matches; el.bench.style.minHeight = ''; $('lanesAll').setAttribute('aria-pressed', 'false'); dirty = true; });
$('lanesAll').addEventListener('click', () => { fewLanes = !fewLanes; $('lanesAll').setAttribute('aria-pressed', String(!fewLanes)); dirty = true; });
$('moreOpen').addEventListener('click', () => $('moreOpen').setAttribute('aria-expanded', String(document.body.classList.toggle('more'))));
for (const tab of $('tabs').children) tab.addEventListener('click', () => {
  // A shorter card must not make the page shorter: the browser would scroll to fit, and the tabs would move under the finger.
  const top = $('tabs').getBoundingClientRect().top;
  el.bench.style.minHeight = Math.max(parseFloat(el.bench.style.minHeight) || 0, el.bench.offsetHeight) + 'px';
  el.bench.dataset.tab = tab.dataset.tab;
  scrollBy(0, $('tabs').getBoundingClientRect().top - top);
  for (const other of $('tabs').children) other.setAttribute('aria-selected', String(other === tab));
  dirty = true;
});

// The cards on the right fold to their title, with the arrow before it or a click on the title.
// Which are folded is kept in this browser. On a phone, where one card shows at a time, none is.
const FOLD_KEY = 'undead-sid.lab.folded';
let folded = new Set();
try { folded = new Set(JSON.parse(localStorage.getItem(FOLD_KEY) || '[]')); } catch (err) { /* none kept */ }
// A card that starts folded, until the visitor has unfolded it once: the column has no room
// for it beside the others. Asked once for each such card, so that a kept choice stays.
const FOLDED_FIRST = ['Grains'];
try {
  const met = new Set(JSON.parse(localStorage.getItem(FOLD_KEY + '.met') || '[]'));
  for (const name of FOLDED_FIRST) if (!met.has(name)) { folded.add(name); met.add(name); }
  localStorage.setItem(FOLD_KEY + '.met', JSON.stringify([...met]));
  localStorage.setItem(FOLD_KEY, JSON.stringify([...folded]));
} catch (err) { for (const name of FOLDED_FIRST) folded.add(name); }
for (const card of document.querySelectorAll('.bench .side > .card')) {
  const title = card.querySelector('h2'), name = card.getAttribute('aria-label');
  const fold = make('button', { type: 'button', className: 'fold' }, icon('down'));
  title.prepend(fold);
  const set = (on) => {
    card.classList.toggle('folded', on);
    fold.setAttribute('aria-expanded', String(!on));
    fold.setAttribute('aria-label', (on ? 'Unfold ' : 'Fold ') + name);
    fold.title = on ? 'Show it' : 'Fold it to its title';
  };
  set(folded.has(name));
  title.addEventListener('click', (event) => {
    const button = event.target.closest('button');
    if ((button && button !== fold) || matchMedia('(max-width: 640px)').matches) return;
    const on = !card.classList.contains('folded');
    set(on);
    if (on) folded.add(name); else folded.delete(name);
    try { localStorage.setItem(FOLD_KEY, JSON.stringify([...folded])); } catch (err) { /* not kept, then */ }
    dirty = true;
  });
}
// The instrument list beside the timeline is no taller than it.
new ResizeObserver(([entry]) => el.bench.style.setProperty('--tall', Math.round(entry.target.offsetHeight) + 'px')).observe(document.querySelector('.card.timeline'));
function layout(h) {
  const lanes = {};
  let at = h, below = h;
  for (const lane of [...LANES].reverse()) {
    if (fewLanes && (lane.key === 'cpu' || lane.key === 'writes')) {
      lanes[lane.key] = { ...lane, top: below + 14, bottom: below + lane.height - 3, line: below };
      below += lane.height;
      continue;
    }
    at -= lane.height;
    lanes[lane.key] = { ...lane, top: at + 14, bottom: at + lane.height - 3, line: at };
  }
  const strip = score && score.unnamed ? 16 : 0;
  return { lanes, top: RULER, bottom: at - strip, strip };
}

function ticks(cycles, width) {
  const steps = [0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1, 2, 5, 10, 20, 30, 60, 120];
  return steps.find((step) => step * CLOCK / cycles * width >= 74) || 300;
}

// The staff: the notes as approximated sheet music, in place of the piano's rows. Time stays
// where it is in the roll, so a note's head is at its start and everything else of the
// timeline works as before. A tune has no beat to read: it is guessed from where the notes
// start, counted in calls of the player, and can be set in the bar that shows with the staff.
const STAFF_KEY = 'undead-sid.lab.staff';
try { staff = localStorage.getItem(STAFF_KEY) === '1'; tracker = localStorage.getItem(STAFF_KEY) === '2'; } catch (err) { /* the roll, then */ }
const VALUES = [16, 12, 8, 6, 4, 3, 2, 1];   // note values in sixteenths, dotted ones among them
const VALUE_BASE = { 16: 16, 12: 8, 8: 8, 6: 4, 4: 4, 3: 2, 2: 2, 1: 1 };
const LETTER = [0, 0, 1, 1, 2, 3, 3, 4, 4, 5, 5, 6], SHARP = [0, 1, 0, 1, 0, 0, 1, 0, 1, 0, 1, 0];
// A MIDI note's place among the white keys: its line or space. C4 is 28.
const degree = (midi) => (Math.floor(midi / 12) - 1) * 7 + LETTER[((midi % 12) + 12) % 12];
// The call of a step. Steps come in pairs: the second of a pair is swing calls off the middle,
// as in players that count 5 and 6 calls in turn, or 5 and 7 for a shuffle.
const gridCall = (m, k) => m.origin + Math.floor(k / 2) * m.step * 2 + (k & 1 ? m.step + m.swing : 0);
function gridIndex(m, call) {
  const k = Math.round((call - m.origin) / m.step);
  let best = k;
  for (const other of [k - 1, k + 1]) if (Math.abs(gridCall(m, other) - call) < Math.abs(gridCall(m, best) - call)) best = other;
  return best;
}
// The calls the notes start at, those of a voice's instrument together: a player may start
// one voice or one instrument a call or two after the others, every time.
function meterCalls() {
  const frame = Math.max(1, score.frame) * meterUnit(), groups = new Map();
  scores.forEach((one, chip) => { if (one) for (const note of one.notes) {
    const key = chip * 4096 + note[VOICE] * 1024 + note[PATCH] + 1;
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(Math.round(note[START] / frame));
  } });
  const all = [...groups.values()], enough = all.filter((calls) => calls.length >= 8);
  // The groups with the most notes say it: a tune read from sampled sound has thousands.
  if (enough.length > METER_GROUPS) { enough.sort((a, b) => b.length - a.length); enough.length = METER_GROUPS; }
  return enough.length ? enough : [all.flat()];
}
// How many calls the guess counts as one: a player called hundreds of times a second is
// measured 5 ms at a time, or the search would take minutes. 1 for all but those.
const METER_GROUPS = 96;
const meterUnit = () => Math.max(1, Math.round(CLOCK / 200 / Math.max(1, score.frame)));
// A step found in units, as calls.
const meterInCalls = (one) => { const unit = meterUnit(); return { ...one, step: one.step * unit, swing: one.swing * unit, origin: one.origin * unit }; };
// The share of the starts that are on a step of this length, each group counting from the
// call that suits it, and the call that the most notes count from.
function meterFit(groups, step, swing) {
  const even = swing === 0, period = even ? step : step * 2, second = even ? -1 : step + swing;
  const votes = new Array(period).fill(0);
  let fits = 0, total = 0;
  for (const calls of groups) {
    const counts = new Array(period).fill(0);
    for (const call of calls) counts[call % period]++;
    let best = [0, 0];
    for (let origin = 0; origin < period; origin++) {
      const here = counts[origin] + (second < 0 ? 0 : counts[(origin + second) % period]);
      if (here > best[0]) best = [here, origin];
    }
    fits += best[0]; total += calls.length; votes[best[1]] += calls.length;
  }
  return { fit: total ? fits / total : 0, origin: votes.indexOf(Math.max(...votes)) };
}
// The swings a step can have: whole calls, so halves for a step of a half, up to a third of it.
function swings(step) {
  const half = step % 1, all = [];
  for (let swing = half ? 0.5 : 0; swing <= step / 3; swing++) { all.push(-swing); if (swing) all.push(swing); }
  return all.length ? all : [half ? -0.5 : 0];
}
// The step with the swing that suits the notes best: even steps unless swung ones do clearly better.
function meterStep(groups, step) {
  const tries = swings(step);
  if (tries[0] === 0) {
    // An even step that nearly all starts are on is not beaten clearly by any swing.
    const even = { step, swing: 0, ...meterFit(groups, step, 0) };
    if (even.fit >= 0.97) return even;
  }
  const all = tries.map((swing) => ({ step, swing, ...meterFit(groups, step, swing) }));
  const best = all.reduce((a, b) => b.fit > a.fit ? b : a);
  return all[0].swing === 0 && all[0].fit >= best.fit - 0.03 ? all[0] : best;
}
// The first bar: where the most and the longest notes start.
function meterShift(m) {
  const frame = Math.max(1, score.frame), bar = m.beats * 4, weights = new Array(bar).fill(0);
  for (const one of scores) if (one) for (const note of one.notes) {
    const k = gridIndex(m, Math.round(note[START] / frame));
    weights[((k % bar) + bar) % bar] += Math.max(1, Math.min(16, gridIndex(m, Math.round(note[END] / frame)) - k));
  }
  return weights.indexOf(Math.max(...weights));
}
// The longest step that nearly all starts are on, up to a quarter of a second.
function meterNow() {
  if (meter) return meter;
  const calls = meterCalls(), size = Math.max(1, score.frame) * meterUnit(), most = Math.max(1, Math.floor(0.26 * CLOCK / size));
  let found = { step: 1, swing: 0, origin: 0, fit: 1 };
  const steps = [];
  for (let twice = 3; twice <= most * 2; twice++) steps.push(meterStep(calls, twice / 2));
  // A step too short to be a sixteenth says that some notes are off the steps, ornaments or
  // voices with a swing of their own: then most of the starts are enough.
  for (const share of [0.95, 0.9]) {
    if (found.step * size / CLOCK >= 0.06) break;
    for (const one of steps) if (one.fit >= share) found = one;
  }
  meter = { ...meterInCalls(found), beats: 4, shift: 0 };
  meter.shift = meterShift(meter);
  return meter;
}

// The voices' notes as note values: a note reaches to the next one of its voice when it sounds
// for half the way or more, is cut at the bar lines and tied over them, and a gap is rests.
function sheetOf() {
  const m = meterNow(), key = [m.step, m.swing, m.origin, m.beats, m.shift, ...transposes].join();
  if (score.sheet && score.sheet.key === key) return score.sheet;
  const frame = Math.max(1, score.frame), bar = m.beats * 4;
  const index = (cycle) => gridIndex(m, Math.round(cycle / frame));
  const lists = [[], [], []];
  score.notes.forEach((note, i) => lists[note[VOICE] % 3].push(i));
  const split = (from, to, put) => {
    while (from < to) {
      const place = (((from - m.shift) % bar) + bar) % bar, room = Math.min(bar - place, to - from);
      const n = VALUES.find((value) => value <= room && place % Math.max(1, VALUE_BASE[value] / 2) === 0) || 1;
      put(from, n, from + n < to);
      from += n;
    }
  };
  const staves = lists.map((list) => {
    const items = [], degrees = [], starts = new Map(), offs = new Set();
    let free = null;
    list.forEach((i, at) => {
      const note = score.notes[i], start = index(note[START]), after = at + 1 < list.length ? score.notes[list[at + 1]] : null;
      const next = after ? index(after[START]) : Infinity;
      let end = Math.max(start + 1, index(note[END]));
      if (after && next - start <= 16 && (note[END] - note[START]) * 2 >= after[START] - note[START]) end = next;
      end = Math.max(start + 1, Math.min(end, next));   // two starts on one step are both drawn there
      starts.set(start, i);
      if (end < next) offs.add(end);
      if (free !== null && start > free) split(free, start, (k, n) => items.push({ k, n, rest: true }));
      split(start, end, (k, n, tie) => items.push({ k, n, i, tie }));
      free = Math.max(free === null ? end : free, end);
      if (note[ROOT] >= 0) degrees.push(degree(heardRoot(note)));
    });
    // The clef that has the voice's middle note nearest the middle line, an octave or two off if need be.
    degrees.sort((a, b) => a - b);
    const middle = degrees.length ? degrees[degrees.length >> 1] : 34;
    const clefs = [['G', 30, 2, ''], ['G', 37, 2, '+8'], ['G', 44, 2, '+15'], ['F', 18, 6, ''], ['F', 11, 6, '-8'], ['F', 4, 6, '-15']];
    const [letter, bottom, line, octave] = clefs.reduce((best, one) => Math.abs(middle - one[1] - 4) < Math.abs(middle - best[1] - 4) ? one : best);
    return { items, starts, offs, clef: { letter, bottom, line, octave } };
  });
  score.sheet = { key, staves };
  return score.sheet;
}

// Where the three staves are: each in a third of the room, five lines with space for ledger lines.
function staffBands(top, bottom) {
  const band = (bottom - top) / 3, gap = Math.max(3, Math.min(9, band / 13));
  return sheetOf().staves.map((one, v) => ({ ...one, gap, base: top + band * (v + 0.5) + 2 * gap, y(d) { return this.base - (d - this.clef.bottom) * this.gap / 2; } }));
}

// A clef, drawn: its line is at y, and u is the space between two lines.
function drawClef(g, treble, x, y, u) {
  const at = (px, py) => [x + px * u, y + py * u];
  g.save();
  g.lineCap = 'round'; g.lineJoin = 'round'; g.strokeStyle = g.fillStyle;
  g.beginPath();
  if (treble) {
    // From the curl around the G line, down and around, up through the staff, over the top and down the stem to its hook.
    g.moveTo(...at(0.25, 0.45));
    g.bezierCurveTo(...at(-0.35, 0.45), ...at(-0.45, -0.55), ...at(0.25, -0.7));
    g.bezierCurveTo(...at(1.05, -0.85), ...at(1.35, 0.55), ...at(0.45, 0.95));
    g.bezierCurveTo(...at(-0.55, 1.35), ...at(-1.25, 0.35), ...at(-0.85, -0.75));
    g.bezierCurveTo(...at(-0.55, -1.7), ...at(0.75, -2.5), ...at(0.7, -3.6));
    g.bezierCurveTo(...at(0.68, -4.3), ...at(0.2, -4.6), ...at(0.0, -3.9));
    g.bezierCurveTo(...at(-0.15, -3.3), ...at(0.1, -1.5), ...at(0.45, 1.6));
    g.bezierCurveTo(...at(0.55, 2.4), ...at(-0.1, 2.6), ...at(-0.35, 2.15));
    g.lineWidth = Math.max(1.2, u * 0.2); g.stroke();
    g.beginPath(); g.arc(...at(-0.25, 2.0), u * 0.24, 0, 7); g.fill();
  } else {
    // A comma from the F line over the top line and down, and the two dots around that line.
    g.moveTo(...at(0.05, 0.1));
    g.bezierCurveTo(...at(0.0, -1.0), ...at(1.9, -1.35), ...at(2.0, -0.05));
    g.bezierCurveTo(...at(2.05, 1.2), ...at(1.0, 2.3), ...at(-0.1, 2.9));
    g.bezierCurveTo(...at(0.9, 2.1), ...at(1.55, 1.1), ...at(1.5, 0.0));
    g.bezierCurveTo(...at(1.45, -0.9), ...at(0.5, -0.9), ...at(0.35, 0.0));
    g.closePath(); g.fill();
    g.beginPath(); g.arc(...at(0.35, 0.05), u * 0.33, 0, 7); g.fill();
    g.beginPath(); g.arc(...at(2.55, -0.5), u * 0.18, 0, 7); g.arc(...at(2.55, 0.5), u * 0.18, 0, 7); g.fill();
  }
  g.restore();
}

function drawStaves(g, bands, w, soft) {
  g.save();
  const font = g.font;
  bands.forEach((band, v) => {
    g.globalAlpha = 0.55; g.fillStyle = soft;
    for (let line = 0; line < 5; line++) g.fillRect(GUTTER, Math.round(band.y(band.clef.bottom + line * 2)), w - GUTTER, 1);
    g.globalAlpha = 1;
    // The clef on its line: G on the second line, F on the fourth, with an 8 or a 15 where it is octaves off.
    g.textAlign = 'center'; g.textBaseline = 'middle';
    const treble = band.clef.letter === 'G';
    drawClef(g, treble, GUTTER - (treble ? 17 : 29), band.y(band.clef.bottom + band.clef.line), band.gap);
    if (band.clef.octave) g.fillText(band.clef.octave.slice(1), GUTTER - 17, band.y(band.clef.bottom + (treble ? 13.5 : -3.5)));
    g.fillStyle = style['--v' + (v + 1)];
    g.fillText(String(v + 1), 10, band.y(band.clef.bottom + 4));
  });
  g.restore();
}

function drawSheet(g, bands, { x, from, to, scale, ink, soft }) {
  hits = [];
  const m = meterNow(), frame = Math.max(1, score.frame), bar = m.beats * 4;
  const xk = (k) => x(gridCall(m, k) * frame);
  // Wide enough steps have note values; narrower ones only the heads' places and lengths.
  // The heads shrink with the room, down to about half the staff's own size.
  const stepPx = m.step * frame * scale, whole = bands[0].gap, s = Math.max(0.55 * whole, Math.min(whole, stepPx / 2.3)), fine = stepPx >= 1.27 * whole;
  const k0 = gridIndex(m, Math.floor(from / frame)) - 1, k1 = gridIndex(m, Math.ceil(to / frame)) + 1;
  const picked = instrument >= 0 ? instrument : selected >= 0 ? score.notes[selected][PATCH] : -1;
  const font = g.font;
  g.save();
  g.textBaseline = 'middle';
  if (stepPx * bar >= 6) for (let b = Math.ceil((k0 - m.shift) / bar); b * bar + m.shift <= k1; b++) {
    const xx = Math.round(xk(b * bar + m.shift)) - 3;
    g.fillStyle = soft; g.globalAlpha = 0.7;
    for (const band of bands) g.fillRect(xx, band.y(band.clef.bottom + 8), 1, band.gap * 4 + 1);
    if (stepPx * bar >= 40 && b >= 0) g.fillText(String(b + 1), xx + 3, bands[0].y(bands[0].clef.bottom + 12));
  }
  for (const band of bands) {
    const { items, clef, gap } = band, rx = s * 0.62, ry = s * 0.45, taken = new Set();
    let at = 0;
    for (let low = 0, high = items.length; low < high;) { const mid = (low + high) >> 1; if (items[mid].k < k0 - 16) { low = mid + 1; at = low; } else high = mid; }
    for (; at < items.length && items[at].k <= k1; at++) {
      const it = items[at], x0 = xk(it.k);
      if (it.rest) {
        if (!fine) continue;
        const yl = (line) => band.y(clef.bottom + line), whole = it.n >= 16 || it.n === bar;
        const rx0 = whole && it.n === bar ? (x0 + xk(it.k + it.n)) / 2 - s * 0.6 : x0 + 2;
        g.globalAlpha = 0.8; g.fillStyle = soft; g.strokeStyle = soft; g.lineWidth = 1.6; g.lineCap = 'round'; g.lineJoin = 'round';
        g.beginPath();
        if (whole) g.fillRect(rx0, yl(6), s * 1.2, s * 0.5);
        else if (it.n >= 8) g.fillRect(rx0, yl(4) - s * 0.5, s * 1.2, s * 0.5);
        else if (it.n >= 4) { g.moveTo(rx0, yl(7)); g.lineTo(rx0 + s * 0.6, yl(5.6)); g.lineTo(rx0, yl(4.4)); g.lineTo(rx0 + s * 0.6, yl(3.2)); g.quadraticCurveTo(rx0 - s * 0.4, yl(3), rx0 + s * 0.3, yl(1.6)); g.stroke(); }
        else {
          g.moveTo(rx0 + s * 0.8, yl(5.4)); g.lineTo(rx0 + s * 0.3, yl(1.4)); g.moveTo(rx0 + s * 0.8, yl(5.4)); g.lineTo(rx0 + 1.5, yl(5)); g.stroke();
          g.beginPath(); g.arc(rx0 + 1.5, yl(5), 1.7, 0, 7); g.fill();
          if (it.n === 1) { g.beginPath(); g.moveTo(rx0 + s * 0.55, yl(3.4)); g.lineTo(rx0 + 0.5, yl(3)); g.stroke(); g.beginPath(); g.arc(rx0 + 0.5, yl(3), 1.7, 0, 7); g.fill(); }
        }
        if ([3, 6, 12].includes(it.n)) { g.beginPath(); g.arc(rx0 + s * 1.2 + 4, yl(5), 1.4, 0, 7); g.fill(); }
        continue;
      }
      const note = score.notes[it.i], unnamed = note[ROOT] < 0, midi = heardRoot(note);
      // A note far off the staff is drawn octaves nearer, with an 8 or a 15 at its head.
      let d = unnamed ? clef.bottom + 9 : degree(midi), fold = 0;
      while (d > clef.bottom + 14) { d -= 7; fold++; }
      while (d < clef.bottom - 6) { d += 7; fold--; }
      const yy = band.y(d);
      const color = noteColor(note), silent = muted.has(note[PATCH]) || mutedVoices >> note[VOICE] & 1, faded = silent || (picked >= 0 ? note[PATCH] !== picked : group.size > 0 && !group.has(note[PATCH]));
      g.globalAlpha = silent ? 0.12 : faded ? 0.3 : 1;
      g.fillStyle = color; g.strokeStyle = color; g.lineCap = 'butt';
      if (!fine) {
        // Of notes too short to tell apart, one for each place.
        const x1 = Math.max(x0 + 2, xk(it.k + it.n) - 1), place = Math.round(x0) * 512 + d;
        if (x1 - x0 < 3 && it.i !== selected) { if (taken.has(place)) continue; taken.add(place); }
        g.fillRect(x0, yy - 1.5, x1 - x0, 3);
        if (it.i === selected) { g.strokeStyle = ink; g.lineWidth = 2; g.strokeRect(x0 - 2, yy - 4, x1 - x0 + 4, 8); }
        hits.push([x0, yy - 3, x1, yy + 3, it.i]);
        continue;
      }
      const cx = x0 + rx + 1, up = d < clef.bottom + 4;
      // Ledger lines, for a note above or below the five.
      if (d < clef.bottom - 1 || d > clef.bottom + 9) {
        g.fillStyle = soft;
        for (let line = clef.bottom - 2, n = 0; line >= d && n < 9; line -= 2, n++) g.fillRect(cx - rx - 3, Math.round(band.y(line)), rx * 2 + 6, 1);
        for (let line = clef.bottom + 10, n = 0; line <= d && n < 9; line += 2, n++) g.fillRect(cx - rx - 3, Math.round(band.y(line)), rx * 2 + 6, 1);
        g.fillStyle = color;
      }
      g.lineWidth = 1.5;
      g.beginPath();
      if (unnamed || noise[it.i]) {
        // No pitch to read, or noise: a cross, as for a drum.
        g.moveTo(cx - rx, yy - ry); g.lineTo(cx + rx, yy + ry); g.moveTo(cx - rx, yy + ry); g.lineTo(cx + rx, yy - ry); g.stroke();
      } else {
        g.ellipse(cx, yy, rx, ry, -0.35, 0, Math.PI * 2);
        if (it.n >= 8) g.stroke(); else g.fill();
      }
      if (it.n < 16) {
        const sx = up ? cx + rx - 0.6 : cx - rx + 0.6, way = up ? -1 : 1, sy = yy + way * s * 3.2;
        g.lineWidth = 1.2; g.beginPath(); g.moveTo(sx, yy); g.lineTo(sx, sy); g.stroke();
        g.lineWidth = 1.7;
        for (let flag = 0; flag < (it.n === 1 ? 2 : it.n <= 3 ? 1 : 0); flag++) {
          g.beginPath(); g.moveTo(sx, sy - way * flag * s * 0.8); g.lineTo(sx + s * 0.9, sy - way * (flag * s * 0.8 + s * 1.1)); g.stroke();
        }
      }
      if ([3, 6, 12].includes(it.n)) { g.beginPath(); g.arc(cx + rx + 3.5, yy - ((d - clef.bottom) % 2 === 0 ? gap / 4 : 0), 1.5, 0, 7); g.fill(); }
      if (!unnamed && SHARP[((midi % 12) + 12) % 12]) {
        // A sharp, as four strokes: a font would be set for every one of them, which is slow.
        const sx = cx - rx - s * 0.75, a = s * 0.22, tall = s * 0.85, wide = s * 0.45;
        g.lineWidth = 1; g.beginPath();
        g.moveTo(sx - a, yy - tall + 1); g.lineTo(sx - a, yy + tall); g.moveTo(sx + a, yy - tall); g.lineTo(sx + a, yy + tall - 1);
        g.stroke();
        g.lineWidth = Math.max(1.5, s * 0.22); g.beginPath();
        g.moveTo(sx - wide, yy - s * 0.22); g.lineTo(sx + wide, yy - s * 0.48); g.moveTo(sx - wide, yy + s * 0.48); g.lineTo(sx + wide, yy + s * 0.22);
        g.stroke();
      }
      if (fold) { g.textAlign = 'center'; g.fillText(Math.abs(fold) === 1 ? '8' : String(Math.abs(fold) * 7 + 1), cx, yy - Math.sign(fold) * (s + 5)); g.textAlign = 'left'; }
      // A tie to the rest of the same note, on the side the stem is not.
      if (it.tie && items[at + 1] && items[at + 1].i === it.i) {
        const far = xk(items[at + 1].k) + 1, side = (up ? 1 : -1) * gap;
        g.lineWidth = 1.2; g.beginPath(); g.moveTo(cx + rx, yy + side * 0.7); g.quadraticCurveTo((cx + rx + far) / 2, yy + side * 1.6, far, yy + side * 0.7); g.stroke();
      }
      if (it.i === selected) { g.strokeStyle = ink; g.lineWidth = 2; g.globalAlpha = 1; g.beginPath(); g.arc(cx, yy, s * 1.15, 0, 7); g.stroke(); }
      hits.push([cx - rx - 2, yy - s * 0.8, cx + rx + 2, yy + s * 0.8, it.i]);
    }
  }
  g.restore();
  g.font = font;
  drawBox(g, ink);
}

// The notes as a tracker has them: a row for every step, running down, the position in the
// middle row, and for each voice the note that starts there and its instrument. Rows are the
// staff's steps, so the beat is the same guess.
function drawTracker(g, { top, bottom, w, now, ink, soft }) {
  hits = [];
  const m = meterNow(), size = Math.max(1, score.frame), bar = m.beats * 4, staves = sheetOf().staves;
  const font = g.font, rowHeight = 17, middle = Math.round((top + bottom) / 2);
  const call = now / size, k = gridIndex(m, Math.round(call));
  // Where the position is between two steps, so that the rows move evenly.
  const under = gridCall(m, k) <= call ? k : k - 1, span = Math.max(1, gridCall(m, under + 1) - gridCall(m, under));
  const at = under + Math.max(0, Math.min(1, (call - gridCall(m, under)) / span));
  const picked = instrument >= 0 ? instrument : selected >= 0 ? score.notes[selected][PATCH] : -1;
  const left = GUTTER + 58, column = Math.min(230, (w - left) / 3);
  g.save();
  g.beginPath(); g.rect(0, top, w, bottom - top); g.clip();
  g.fillStyle = style['--panel']; g.fillRect(GUTTER, top, w - GUTTER, bottom - top);
  g.font = '12px ui-monospace, Menlo, Consolas, monospace';
  g.textBaseline = 'middle'; g.textAlign = 'left';
  const first = Math.floor(at - (middle - top) / rowHeight) - 1, last = Math.ceil(at + (bottom - middle) / rowHeight) + 1;
  for (let row = first; row <= last; row++) {
    const yy = middle + (row - at) * rowHeight, place = (((row - m.shift) % bar) + bar) % bar, number = Math.floor((row - m.shift) / bar);
    // A bar's first row and every beat are shaded, as a tracker marks every fourth row.
    if (place % 4 === 0) { g.fillStyle = style['--key']; g.globalAlpha = place ? 0.5 : 1; g.fillRect(GUTTER, yy - rowHeight / 2, w - GUTTER, rowHeight); g.globalAlpha = 1; }
    if (number >= 0) { g.fillStyle = soft; g.globalAlpha = place ? 0.7 : 1; g.fillText(String(number + 1).padStart(3, ' ') + ':' + String(place).padStart(2, '0'), GUTTER + 6, yy); g.globalAlpha = 1; }
    staves.forEach((one, v) => {
      const x0 = left + v * column, i = one.starts.get(row);
      if (i === undefined) {
        g.fillStyle = soft; g.globalAlpha = one.offs.has(row) ? 0.9 : 0.35;
        g.fillText(one.offs.has(row) ? '===' : '...', x0, yy); g.globalAlpha = 1;
        return;
      }
      const note = score.notes[i], midi = heardRoot(note), patch = note[PATCH] >= 0 ? score.patches[note[PATCH]] : null;
      const name = noise[i] ? '***' : note[ROOT] < 0 ? '---' : NAMES[((midi % 12) + 12) % 12].padEnd(2, '-') + (Math.floor(midi / 12) - 1);
      const silent = muted.has(note[PATCH]) || mutedVoices >> note[VOICE] & 1, faded = silent || (picked >= 0 ? note[PATCH] !== picked : group.size > 0 && !group.has(note[PATCH]));
      g.globalAlpha = silent ? 0.15 : faded ? 0.4 : 1;
      g.fillStyle = ink; g.fillText(name, x0, yy);
      const after = x0 + g.measureText(name + ' ').width;
      g.fillStyle = noteColor(note); g.fillText((String(note[PATCH] + 1).padStart(2, '0') + ' ' + (patch ? patch.name : '')).slice(0, Math.max(2, Math.floor((column - 48) / 7.3))), after, yy);
      g.globalAlpha = 1;
      if (i === selected) { g.strokeStyle = ink; g.lineWidth = 1.5; g.strokeRect(x0 - 3.5, yy - rowHeight / 2 + 0.5, column - 8, rowHeight - 1); }
      hits.push([x0 - 3, yy - rowHeight / 2, x0 + column - 10, yy + rowHeight / 2, i]);
    });
  }
  // The row the position is in, and the voices' names, which stay at the top.
  g.fillStyle = style['--accent']; g.globalAlpha = 0.22; g.fillRect(GUTTER, middle - rowHeight / 2, w - GUTTER, rowHeight); g.globalAlpha = 1;
  g.fillRect(GUTTER, middle - rowHeight / 2, 3, rowHeight);
  g.fillStyle = style['--panel']; g.fillRect(GUTTER, top, w - GUTTER, rowHeight + 2);
  g.fillStyle = style['--border']; g.fillRect(GUTTER, top + rowHeight + 2, w - GUTTER, 1);
  g.fillStyle = soft; g.fillText('bar', GUTTER + 6, top + rowHeight / 2 + 1);
  for (let v = 0; v < 3; v++) { g.fillStyle = style['--v' + (v + 1)]; g.fillText('voice ' + (v + 1), left + v * column, top + rowHeight / 2 + 1); }
  g.restore();
  g.font = font;
}

function setNotesAs(what) {
  staff = what === 1; tracker = what === 2;
  try { localStorage.setItem(STAFF_KEY, String(what)); } catch (err) { /* not kept */ }
  showStaff();
  dirty = true;
}
function showStaff() {
  $('asRoll').setAttribute('aria-pressed', String(!staff && !tracker));
  $('asStaff').setAttribute('aria-pressed', String(staff));
  $('asTracker').setAttribute('aria-pressed', String(tracker));
  $('staffSet').hidden = !(staff || tracker) || !score;
  if (!(staff || tracker) || !score) return;
  const m = meterNow(), bar = m.beats * 4;
  $('staffStep').value = m.step; $('staffSwing').value = m.swing; $('staffBeats').value = m.beats; $('staffShift').value = m.shift; $('staffShift').max = bar - 1;
  const beats = 60 / (4 * m.step * Math.max(1, score.frame) / CLOCK);
  $('staffSays').textContent = Math.round(beats) + ' beats a minute, ' + Math.round(m.fit * 100) + ' % of the notes start on a step';
}
function staffSet(change) {
  if (!score) return;
  change(meterNow());
  showStaff();
  dirty = true;
}
$('asRoll').addEventListener('click', () => setNotesAs(0));
$('asTracker').addEventListener('click', () => setNotesAs(2));
$('asStaff').addEventListener('click', () => {
  setNotesAs(1);
  // Note values need room: zoomed in until a step has it, where the view is wider than that.
  if (score) {
    const have = meterNow().step * Math.max(1, score.frame) * (el.lanes.clientWidth - GUTTER) / (view[1] - view[0]);
    if (have > 0 && have < 20) zoom(have / 20);
  }
  dirty = true;
});
$('staffStep').addEventListener('change', (event) => staffSet((m) => {
  const unit = meterUnit(), step = Math.max(1, Math.min(48, Math.round(Number(event.target.value) / unit * 2) / 2 || m.step / unit));
  Object.assign(m, meterInCalls(meterStep(meterCalls(), step)));
  m.shift = meterShift(m);
}));
$('staffSwing').addEventListener('change', (event) => staffSet((m) => {
  const unit = meterUnit(), step = m.step / unit, half = step % 1, swing = Math.round((Number(event.target.value) || 0) / unit - half) + half;
  const fit = meterFit(meterCalls(), step, Math.max(-step + 1, Math.min(step - 1, swing)));
  Object.assign(m, { swing: Math.max(-step + 1, Math.min(step - 1, swing)) * unit, fit: fit.fit, origin: fit.origin * unit });
  m.shift = meterShift(m);
}));
$('staffBeats').addEventListener('change', (event) => staffSet((m) => { m.beats = Math.max(1, Math.min(12, Math.round(Number(event.target.value)) || m.beats)); m.shift = meterShift(m); }));
$('staffShift').addEventListener('change', (event) => staffSet((m) => { const bar = m.beats * 4; m.shift = (((Math.round(Number(event.target.value)) || 0) % bar) + bar) % bar; }));
$('staffGuess').addEventListener('click', () => { meter = null; showStaff(); dirty = true; });

function drawTimeline(now) {
  const [g, w, h] = surface(el.lanes);
  const { lanes, top, bottom, strip } = layout(h);
  const scale = (w - GUTTER) / (view[1] - view[0]);
  // Moved by whole pixels, so that everything keeps its shape while the view follows.
  const from = Math.round(view[0] * scale) / scale, to = from + view[1] - view[0];
  // Not further out than a graphics driver is sure to take.
  const x = (cycle) => Math.max(-20000, Math.min(20000, GUTTER + (cycle - from) * scale));
  const [low, high] = pitchRange(), rowHeight = (bottom - top) / (high - low + 1);
  const y = (midi) => bottom - (midi - low + 0.5) * rowHeight;
  const muted = style['--muted'], grid = style['--grid'], ink = style['--text'];

  const bands = staff && score ? staffBands(top, bottom + strip) : null, rows = tracker && Boolean(score);
  if (bands) drawStaves(g, bands, w, muted);
  // The piano's rows: black keys shaded, a line and a name at every C.
  else if (!rows) for (let key = low; key <= high; key++) {
    const black = [1, 3, 6, 8, 10].includes(((key % 12) + 12) % 12), yy = y(key);
    if (black) { g.fillStyle = style['--key']; g.fillRect(GUTTER, yy - rowHeight / 2, w - GUTTER, rowHeight); }
    g.fillStyle = black ? muted : style['--panel-2'];
    g.fillRect(GUTTER - 16, yy - rowHeight / 2 + 0.5, 14, Math.max(1, rowHeight - 1));
    if (key % 12 === 0) {
      g.fillStyle = grid; g.fillRect(GUTTER, yy + rowHeight / 2, w - GUTTER, 1);
      g.fillStyle = muted; g.textAlign = 'right'; g.fillText(noteName(key), GUTTER - 20, yy);
    }
  }
  g.textAlign = 'left';

  // Time, and the calls of the player once they are far enough apart to tell.
  const step = ticks(to - from, w - GUTTER), digits = step < 0.01 ? 3 : step < 0.1 ? 2 : step < 1 ? 1 : 0;
  for (let t = Math.ceil(seconds(from) / step); t * step * CLOCK < to; t++) {
    const xx = Math.round(x(t * step * CLOCK));
    g.fillStyle = grid; g.fillRect(xx, RULER - 6, 1, h);
    g.fillStyle = muted;
    const s = t * step;
    g.fillText(Math.floor(s / 60) + ':' + (s % 60).toFixed(digits).padStart(digits ? digits + 3 : 2, '0'), xx + 3, 9);
  }
  if (!frameCount) return;
  const first = frameAt(from), last = frameAt(to);
  // The pixels of a call, the same wherever the view is: what is drawn depends on it.
  const perCall = scale * Math.max(1, frameCount > 1 ? (frameCycle(frameCount - 1) - frameCycle(0)) / (frameCount - 1) : CLOCK / 50);

  g.save();
  g.beginPath(); g.rect(GUTTER, 0, w - GUTTER, h); g.clip();
  if (perCall > 12) {
    g.fillStyle = style['--border'];
    for (let f = first; f <= last; f++) g.fillRect(Math.round(x(frameCycle(f))), top, 1, h);
  }
  const range = selecting || loop;
  if (range) {
    g.fillStyle = style['--accent']; g.globalAlpha = 0.14;
    g.fillRect(x(range[0]), 0, x(range[1]) - x(range[0]), h);
    g.globalAlpha = 1;
    g.fillRect(x(range[0]), 0, 2, RULER); g.fillRect(x(range[1]) - 2, 0, 2, RULER);
  }
  if (rows) hits = [];
  else if (bands) drawSheet(g, bands, { x, from, to, scale, ink, soft: muted });
  else drawNotes(g, { x, y, from, to, rowHeight, bottom, strip, ink, muted });
  // The pitch in the registers: over the notes when zoomed in, alone until they are found.
  if (!bands && !rows && (!score || perCall > 0.7)) drawPitch(g, { x, y, first, last, perCall, top, bottom });
  drawLanes(g, lanes, { x, from, to, first, last, perCall, w, muted });

  const at = GUTTER + (now - view[0]) * scale;   // where it is, not moved by whole pixels
  g.fillStyle = ink;
  g.fillRect(Math.round(at), 0, 1.5, h);
  g.beginPath(); g.moveTo(at - 5, 0); g.lineTo(at + 6, 0); g.lineTo(at + 0.75, 7); g.fill();
  if (rows) drawTracker(g, { top, bottom: bottom + strip, w, now, ink, soft: muted });
  g.restore();

  for (const lane of Object.values(lanes)) {
    g.fillStyle = style['--border']; g.fillRect(0, lane.line, w, 1);
    const width = g.measureText(lane.title).width;
    g.fillStyle = style['--panel']; g.globalAlpha = 0.8; g.fillRect(GUTTER, lane.line + 1, width + 10, 13); g.globalAlpha = 1;
    g.fillStyle = muted; g.fillText(lane.title, GUTTER + 4, lane.line + 8);
  }
  g.textAlign = 'right'; g.fillStyle = muted;
  g.fillText('100%', GUTTER - 4, lanes.pulse.top + 4); g.fillText('0', GUTTER - 4, lanes.pulse.bottom - 4);
  g.fillText('2047', GUTTER - 4, lanes.cutoff.top + 4); g.fillText('0', GUTTER - 4, lanes.cutoff.bottom - 4);
  g.fillText('15', GUTTER - 4, lanes.volume.top + 4); g.fillText('0', GUTTER - 4, lanes.volume.bottom - 4);
  g.fillText(Math.round(cpuScale() * 100) + '%', GUTTER - 4, lanes.cpu.top + 4); g.fillText('0', GUTTER - 4, lanes.cpu.bottom - 4);
  if (strip && !bands && !rows) g.fillText('no note', GUTTER - 4, bottom + strip / 2);
  g.textAlign = 'left';
}

let stripes = {};
function striped(g, color) {
  if (!stripes[color]) {
    const tile = make('canvas', { width: 6, height: 6 }), t = tile.getContext('2d');
    t.strokeStyle = color; t.lineWidth = 1.6;
    t.beginPath(); t.moveTo(-1, 7); t.lineTo(7, -1); t.moveTo(-4, 4); t.lineTo(4, -4); t.moveTo(2, 10); t.lineTo(10, 2); t.stroke();
    stripes[color] = g.createPattern(tile, 'repeat');
  }
  return stripes[color];
}

function drawNotes(g, { x, y, from, to, rowHeight, bottom, strip, ink }) {
  hits = [];
  if (!score) return;
  const picked = instrument >= 0 ? instrument : selected >= 0 ? score.notes[selected][PATCH] : -1;
  const height = Math.max(6, rowHeight - 1), labels = [], taken = new Set();
  g.lineWidth = 1;
  for (let i = after(score.notes.length, (index) => score.notes[index][START], from - score.longest - 1); i < score.notes.length; i++) {
    const note = score.notes[i];
    if (note[END] < from) continue;
    if (note[START] > to) break;
    const x0 = x(note[START]), x1 = Math.max(x0 + 2, x(note[END]) - 1);
    const unnamed = note[ROOT] < 0;
    // Of notes too short to tell apart, one for each place: there can be hundreds of thousands.
    if (x1 - x0 < 3 && i !== selected) {
      const place = Math.round(x0) * 256 + heardRoot(note) + 1;
      if (taken.has(place)) continue;
      taken.add(place);
    }
    const y0 = unnamed ? bottom + 3 : y(heardRoot(note)) - height / 2, tall = unnamed ? strip - 5 : height;
    const color = noteColor(note), silent = muted.has(note[PATCH]) || mutedVoices >> note[VOICE] & 1, faded = silent || (picked >= 0 ? note[PATCH] !== picked : group.size > 0 && !group.has(note[PATCH]));
    if (x1 - x0 > 4) {
      g.globalAlpha = silent ? 0.06 : faded ? 0.18 : 0.42;
      g.fillStyle = noise[i] ? striped(g, color) : color;
      g.beginPath(); g.roundRect(x0, y0, x1 - x0, tall, Math.min(3, tall / 2)); g.fill();
      g.globalAlpha = faded ? 0.3 : 1;
      g.strokeStyle = color; g.stroke();
    } else {
      // A narrow one is its color alone: the box under it was covered, and took the time.
      g.globalAlpha = faded ? 0.3 : 1;
      g.fillStyle = color; g.fillRect(x0, y0, x1 - x0, tall);
    }
    if (i === selected) {
      g.strokeStyle = ink; g.lineWidth = 2;
      g.beginPath(); g.roundRect(x0 - 1.5, y0 - 1.5, x1 - x0 + 3, tall + 3, 4); g.stroke();
      g.lineWidth = 1;
    }
    // Above the box, where the pitch line does not cross it, unless another name is there.
    if (!unnamed && (x1 - Math.max(x0, GUTTER) > 24 || i === selected)) {
      const room = x1 - Math.max(x0, GUTTER), text = noteName(heardRoot(note)) + (room > 44 || i === selected ? ' ' + heardRoot(note) : '');
      const at = Math.max(x0, GUTTER) + 2, up = i === selected ? 9 : 6, box = [at, y0 - up - 6, at + g.measureText(text).width + 4, y0 - 1];
      if (!labels.some((other) => box[0] < other[2] && other[0] < box[2] && box[1] < other[3] && other[1] < box[3])) {
        labels.push(box);
        g.globalAlpha = faded ? 0.4 : 1;
        g.fillStyle = ink;
        g.fillText(text, at, y0 - up);
      }
    }
    hits.push([x0, y0, x1, y0 + tall, i]);
  }
  g.globalAlpha = 1;
  drawBox(g, ink);
}

// The box being dragged to select notes.
function drawBox(g, ink) {
  if (boxing) {
    const [a, b, c, d] = boxing;
    g.save(); g.strokeStyle = ink; g.fillStyle = ink; g.setLineDash([4, 3]);
    g.globalAlpha = 0.08; g.fillRect(Math.min(a, c), Math.min(b, d), Math.abs(c - a), Math.abs(d - b));
    g.globalAlpha = 1; g.strokeRect(Math.min(a, c) + 0.5, Math.min(b, d) + 0.5, Math.abs(c - a), Math.abs(d - b));
    g.restore();
  }
}

function drawPitch(g, { x, y, first, last, perCall, top, bottom }) {
  const step = Math.max(1, Math.floor(0.5 / perCall)), moved = shifts.length > 4;
  g.save();
  g.beginPath(); g.rect(GUTTER, top, 1e5, bottom - top); g.clip();
  g.lineWidth = score ? 1 : 2;
  g.globalAlpha = score ? 0.75 : 1;
  for (let v = 0; v < 3; v++) {
    const base = v * 7;
    g.strokeStyle = score ? style['--text'] : style['--v' + (v + 1)];
    g.beginPath();
    let before = null;
    for (let f = first - first % step; f <= last; f += step) {
      const control = left(f, base + 4), frequency = leftWord(f, base);
      // Heard while the envelope is up; until that is known, while the gate is on.
      const cycle = frameCycle(f), level = envelopeAt(v, cycle + point);
      const sounds = (control & 0xF0) && !(control & 8) && frequency > 20 && (level < 0 ? control & 1 : level > 6);
      if (!sounds) { before = null; continue; }
      // The frequency is what the call left, so the transposition is the one at its end: a note starts inside a call.
      const midi = registerMidi(frequency) + (moved ? 12 * Math.log2(byAt(f + 1 < frameCount ? frameCycle(f + 1) - 1 : end)[v]) : 0), xx = x(cycle), yy = y(midi);
      const next = f + step < frameCount ? x(frameCycle(Math.min(f + step, frameCount - 1))) : x(end);
      // Less than a semitone and a half on is a slide or vibrato; more is a step.
      if (before !== null && Math.abs(before - midi) < 1.5) g.lineTo(xx, yy); else g.moveTo(xx, yy);
      g.lineTo(next, yy);
      before = midi;
    }
    g.stroke();
  }
  g.restore();
}

// For each call, how many of its writes change what the register holds: many players write
// every register in every call. Goes on from where it was as the recording comes in.
let changes = { of: '' };
function countChanges() {
  const of = opening + ',' + take;
  if (changes.of !== of) changes = { of, write: 0, frame: 0, registers: new Int16Array(32).fill(-1), counts: new Uint32Array(1024) };
  const { registers } = changes;
  if (changes.counts.length < frameCount) { const more = new Uint32Array(frameCount * 2); more.set(changes.counts); changes.counts = more; }
  for (; changes.write < writeCount; changes.write++) {
    const cycle = writes[changes.write * 2], word = writes[changes.write * 2 + 1], register = word & 31;
    while (changes.frame + 1 < frameCount && frameCycle(changes.frame + 1) <= cycle) changes.frame++;
    if (registers[register] === word >> 8) continue;
    registers[register] = word >> 8;
    changes.counts[changes.frame]++;
  }
  return changes.counts;
}

// How many writes each group of calls has, over the whole recording, and the height for the
// bars: a little above all but the fullest hundredth, such as the call that sets a tune up.
let barsOf = '', bars = null;
function writeBars(calls) {
  const wanted = [opening, take, calls, frameCount, writeCount].join();
  if (wanted === barsOf) return bars;
  const counts = new Uint32Array(Math.ceil(frameCount / calls)), changed = new Uint32Array(counts.length), perCall = countChanges();
  for (let f = 0; f < frameCount; f++) changed[Math.floor(f / calls)] += perCall[f];
  for (let bar = 0, from = 0; bar < counts.length; bar++) {
    const next = (bar + 1) * calls, until = next < frameCount ? writeAfter(frameCycle(next) - 1) : writeCount;
    counts[bar] = until - from;
    from = until;
  }
  barsOf = wanted;
  return bars = { counts, changed, most: Math.max(1, counts.slice().sort()[Math.floor(counts.length * 0.99)] * 1.2) };
}

function drawLanes(g, lanes, { x, from, to, first, last, perCall, w, muted }) {
  const height = (lane) => lane.bottom - lane.top;
  // A value a call, held until the next: the registers' own shape.
  const line = (lane, color, value, full) => {
    const step = Math.max(1, Math.floor(0.5 / perCall));
    // As rectangles, a level and the step to it: Firefox takes 25 times as long to stroke
    // a path of this many corners at this width, 15 ms a drawing for the five lines.
    g.fillStyle = color;
    let before = null;
    // From a multiple of the step, so that the same calls are drawn wherever the view is.
    for (let f = first - first % step; f <= last; f += step) {
      const v = value(f);
      if (v === null) { before = null; continue; }
      const yy = lane.bottom - v / full * height(lane), xx = x(frameCycle(f));
      g.fillRect(xx - 0.75, yy - 0.75, (f + step <= last ? x(frameCycle(f + step)) : x(Math.min(to, end))) - xx + 1.5, 1.5);
      if (before !== null && before !== yy) g.fillRect(xx - 0.75, Math.min(before, yy), 1.5, Math.abs(before - yy));
      before = yy;
    }
  };
  for (let v = 0; v < 3; v++) {
    const color = style['--v' + (v + 1)];
    line(lanes.pulse, color, (f) => left(f, v * 7 + 4) & 0x40 ? leftWord(f, v * 7 + 2) & 0xFFF : null, 4095);
    const lane = lanes.envelope, step = Math.max(1, Math.floor((view[1] - view[0]) / point / (w - GUTTER) / 2));
    // A thinner line in Firefox, which takes 25 times as long to stroke this one at 1.5.
    g.strokeStyle = color; g.lineWidth = FIREFOX ? 1 : 1.5; g.beginPath();
    let open = false;
    for (let i = Math.max(0, Math.floor(Math.floor(from / point) / step) - 1) * step; i * point <= to; i += step) {
      const level = envelopeAt(v, i * point);
      if (level < 0) break;
      // A point is the level at the end of its 5 ms.
      const xx = x((i + 1) * point), yy = lane.bottom - level / 255 * height(lane);
      if (open) g.lineTo(xx, yy); else g.moveTo(xx, yy);
      open = true;
    }
    g.stroke();
  }
  line(lanes.cutoff, style['--accent-2'], (f) => (left(f, 23) & 7) && (left(f, 24) & 0x70) ? left(f, 22) << 3 | left(f, 21) & 7 : null, 2047);
  // The volume: a line, and a bar where the tune plays samples through it.
  const volume = lanes.volume;
  line(volume, style['--accent-2'], (f) => left(f, 24) & 15, 15);
  g.fillStyle = style['--accent'];
  const every = Math.max(1, Math.floor(0.25 / perCall));
  for (let f = first - first % every; f <= last; f += every) {
    if (left(f, 25) < 8) continue;
    const high = volume.bottom - left(f, 27) / 15 * height(volume), low = volume.bottom - left(f, 26) / 15 * height(volume);
    g.fillRect(x(frameCycle(f)), high, Math.max(1, perCall), Math.max(1, low - high));
  }
  // CPU time: the busiest call of those that share a column.
  const cpu = lanes.cpu, top = cpuScale(), group = Math.max(1, Math.ceil(1 / perCall));
  g.fillStyle = style['--accent-2']; g.globalAlpha = 0.75;
  for (let f = first - first % group; f <= last; f += group) {
    let most = 0;
    for (let k = f; k < f + group && k < frameCount; k++) most = Math.max(most, busy(k));
    if (!most) continue;
    const x0 = x(frameCycle(f)), x1 = f + group < frameCount ? x(frameCycle(f + group)) : x(end), tall = Math.max(1, Math.min(1, most / top) * height(cpu));
    g.fillRect(x0, cpu.bottom - tall, Math.max(1, x1 - x0 - (perCall > 4 ? 1 : 0)), tall);
  }
  g.globalAlpha = 1;
  // Writes: one mark each when there is room, otherwise how many there are.
  const lane = lanes.writes;
  // By how many there are on the whole, so that it does not change back and forth.
  const a = writeAfter(from - 1), b = writeAfter(to), room = perCall * frameCount / Math.max(1, writeCount);
  if ((w - GUTTER) / room < 1500 && b - a < 6000) {
    for (let i = a; i < b; i++) {
      const word = writes[i * 2 + 1], register = word & 255, xx = x(writes[i * 2]);
      g.fillStyle = register < 21 ? style['--v' + (Math.floor(register / 7) + 1)] : style['--accent-2'];
      g.fillRect(xx, lane.top + 2, 1.5, height(lane) - 2);
    }
    if (room > 4) {
      // As many as fit, on three lines.
      const free = [0, 0, 0];
      for (let i = a; i < b; i++) {
        const word = writes[i * 2 + 1], xx = x(writes[i * 2]) + 3, row = free.findIndex((until) => until <= xx);
        if (row < 0) continue;
        const text = (word & 255).toString(16).toUpperCase().padStart(2, '0') + '=' + (word >> 8).toString(16).toUpperCase().padStart(2, '0');
        g.fillStyle = style['--text'];
        g.fillText(text, xx, lane.top + 8 + row * 13);
        free[row] = xx + g.measureText(text).width + 6;
      }
    }
  } else {
    // A bar is a whole number of calls, counted from the recording's start: columns fixed to
    // the screen would hold now two and now three, and flicker while the view moves.
    const calls = Math.max(1, Math.ceil(3 / perCall)), { counts, changed, most } = writeBars(calls);
    g.fillStyle = muted;
    for (let bar = Math.floor(first / calls); bar < counts.length && bar * calls <= last; bar++) {
      const x0 = Math.round(x(frameCycle(bar * calls))), x1 = (bar + 1) * calls < frameCount ? Math.round(x(frameCycle((bar + 1) * calls))) : Math.round(x(end));
      // One rectangle where the two are as tall, the usual case.
      const all = Math.min(1, counts[bar] / most) * height(lane), tall = Math.min(1, changed[bar] / most) * height(lane), wide = Math.max(1, x1 - x0 - 1);
      if (all > tall) { g.globalAlpha = 0.3; g.fillRect(x0, lane.bottom - all, wide, all - tall); g.globalAlpha = 1; }
      g.fillRect(x0, lane.bottom - tall, wide, tall);
    }
  }
}

// The whole recording: the output's peaks, and what the timeline shows of it.
let overviewImage = null;
const overviewLength = () => complete ? Math.max(end, CLOCK / 10) : Number(el.length.value) * CLOCK;
function drawOverview(now) {
  const [g, w, h] = surface(el.overview);
  const total = overviewLength(), x = (cycle) => cycle / total * w;
  const chip = mos8580, waveBottom = h - 6, middle = waveBottom / 2;
  if (overviewDirty || !overviewImage || overviewImage.width !== el.overview.width || overviewImage.height !== el.overview.height) {
    overviewDirty = false;
    overviewImage ??= make('canvas');
    overviewImage.width = el.overview.width; overviewImage.height = el.overview.height;
    const o = overviewImage.getContext('2d');
    o.scale(devicePixelRatio, devicePixelRatio);
    const list = points[chip], count = pointCount[chip];
    let peak = 24;
    for (let i = 0; i < count; i++) peak = Math.max(peak, Math.abs(list[i * POINT_BYTES + 3] << 24 >> 24), Math.abs(list[i * POINT_BYTES + 4] << 24 >> 24));
    o.fillStyle = style['--accent'];
    for (let column = 0; column < w; column++) {
      let low = 127, high = -127;
      const a = Math.floor(column / w * total / point), b = Math.max(a + 1, Math.floor((column + 1) / w * total / point));
      for (let i = a; i < b && i < count; i++) { low = Math.min(low, list[i * POINT_BYTES + 3] << 24 >> 24); high = Math.max(high, list[i * POINT_BYTES + 4] << 24 >> 24); }
      if (high >= low) o.fillRect(column, middle - high / peak * middle, 1, Math.max(1, (high - low) / peak * middle));
    }
    // How far the recording and the exact jumps have come.
    o.fillStyle = style['--grid']; o.fillRect(0, h - 4, w, 4);
    o.fillStyle = style['--border']; o.fillRect(0, h - 4, x(end), 4);
    o.fillStyle = style['--accent-2']; o.fillRect(0, h - 4, x(Math.min(end, ready[chip] + (complete ? 2 * point : 0))), 4);
  }
  g.drawImage(overviewImage, 0, 0, w, h);
  if (loop) { g.fillStyle = style['--accent-2']; g.globalAlpha = 0.25; g.fillRect(x(loop[0]), 0, x(loop[1] - loop[0]), waveBottom); g.globalAlpha = 1; }
  g.strokeStyle = style['--text']; g.lineWidth = 1.5;
  g.fillStyle = style['--text']; g.globalAlpha = 0.1; g.fillRect(x(view[0]), 0, x(view[1] - view[0]), waveBottom); g.globalAlpha = 1;
  g.strokeRect(x(view[0]) + 0.75, 0.75, Math.max(3, x(view[1] - view[0]) - 1.5), waveBottom - 1.5);
  g.fillStyle = style['--text']; g.fillRect(x(now), 0, 1.5, waveBottom);
}

// ---- the view ----

const MIN_VIEW = CLOCK / 500;
function setView(from, to) {
  const total = overviewLength(), length = Math.max(MIN_VIEW, Math.min(to - from, total));
  from = Math.max(0, Math.min(from, total - length));
  view = [from, from + length];
  dirty = true;
}
function zoom(factor, around) {
  const at = around ?? (position() >= view[0] && position() <= view[1] ? position() : (view[0] + view[1]) / 2);
  setView(at - (at - view[0]) * factor, at + (view[1] - at) * factor);
}
function reveal(cycle) {
  const length = view[1] - view[0];
  if (cycle < view[0] || cycle > view[1]) setView(cycle - length * 0.3, cycle + length * 0.7);
}
function setFollow(on) {
  if (following !== on) { following = on; updateButtons(); }
}

// Drawing gets a third of the time at most, so a recording that takes long to draw is
// drawn less often and the page still answers.
let restUntil = 0;
function frame() {
  requestAnimationFrame(frame);
  if (el.bench.hidden || (!playing && !grains && !dirty)) return;
  const began = performance.now();
  if (began < restUntil) return;
  draw();
  const took = performance.now() - began;
  // Not for longer than a quarter of a second: one slow drawing must not stop the next few.
  restUntil = took > 10 ? began + Math.min(took * 3, 250) : 0;
}

let wordsDrawn = 0;
function draw() {
  const now = position();
  if (playing && following) {
    const length = view[1] - view[0], edge = view[0] + length * 0.6;
    if (now > edge) setView(now - length * 0.6, now + length * 0.4);
    else if (now < view[0]) setView(now - length * 0.1, now + length * 0.9);
  }
  dirty = false;
  // Text that changes has the page laid out again: while it plays, as often as one can read.
  const words = !(playing || grains) || performance.now() - wordsDrawn > 60;
  // The canvases first and the page's own text and classes after them: see drawRegisters.
  drawTimeline(now);
  drawOverview(now);
  if (inView.has(curve)) drawCurve(live ? live.registers : heardRegisters(registersAt(now).registers, now));
  drawScopes(now);
  drawSpectrum();
  drawMix();
  drawGrains();
  drawGrainCurve();
  drawInstruments(now);
  if (words && (inView.has(el.registers) || inView.has(el.filterRows))) drawRegisters(now, live);
  if (words) { wordsDrawn = performance.now(); el.time.textContent = clock(now); }
}
requestAnimationFrame(frame);

// ---- pointer and keys ----

const cycleAt = (event) => {
  const box = el.lanes.getBoundingClientRect();
  return view[0] + (event.clientX - box.left - GUTTER) / (box.width - GUTTER) * (view[1] - view[0]);
};
const place = (event) => { const box = el.lanes.getBoundingClientRect(); return [event.clientX - box.left, event.clientY - box.top]; };
function noteUnder(event) {
  const [px, py] = place(event), slack = event.pointerType === 'touch' ? 8 : 3;
  let best = -1, nearest = Infinity;
  for (const [x0, y0, x1, y1, index] of hits) {
    const dx = Math.max(x0 - px, 0, px - x1), dy = Math.max(y0 - py, 0, py - y1);
    if (dx <= slack && dy <= slack && dx + dy < nearest) { nearest = dx + dy; best = index; }
  }
  return best;
}

function select(index, go) {
  selected = index;
  instrument = -1;
  if (go) { setFollow(playing); jump(score.notes[index][START]); }
  showInstruments();
  showNote();
  updateButtons();
  dirty = true;
}
function stepNote(direction) {
  if (!score || !score.notes.length) return;
  const same = instrument >= 0 ? instrument : -1;
  const fits = (note) => same < 0 || note[PATCH] === same;
  let index = selected;
  if (index < 0) {
    index = after(score.notes.length, (i) => score.notes[i][START], position());
    if (direction > 0) index--;
  }
  do index += direction; while (score.notes[index] && !fits(score.notes[index]));
  if (!score.notes[index]) return;
  const keep = instrument;
  select(index, true);
  instrument = keep;
}

const pointers = new Map();
let drag = null;
let clicked = -1;             // the note under the last click, for a double click
el.lanes.addEventListener('pointerdown', (event) => {
  if (!end || event.button) return;
  el.lanes.setPointerCapture(event.pointerId);
  pointers.set(event.pointerId, event.clientX);
  if (pointers.size === 2) {
    const [a, b] = [...pointers.values()];
    drag = { pinch: Math.max(20, Math.abs(a - b)), view: [...view] };
    selecting = null; boxing = null;
    return;
  }
  const [px, py] = place(event);
  drag = { x: event.clientX, y: event.clientY, view: [...view], ruler: py < RULER || event.shiftKey, from: cycleAt(event), moved: false };
  if (!drag.ruler && score && (boxTool || event.ctrlKey || event.metaKey)) drag.box = [px, py, px, py];
});
el.lanes.addEventListener('pointermove', (event) => {
  if (pointers.has(event.pointerId)) pointers.set(event.pointerId, event.clientX);
  if (!drag) return hover(event);
  el.tip.hidden = true;
  const width = el.lanes.clientWidth - GUTTER;
  if (drag.pinch) {
    if (pointers.size < 2) return;
    const [a, b] = [...pointers.values()], box = el.lanes.getBoundingClientRect();
    const factor = drag.pinch / Math.max(20, Math.abs(a - b)), share = ((a + b) / 2 - box.left - GUTTER) / width;
    const length = drag.view[1] - drag.view[0], at = drag.view[0] + share * length;
    setView(at - share * length * factor, at + (1 - share) * length * factor);
    return;
  }
  if (!drag.moved && Math.abs(event.clientX - drag.x) < 5 && !(drag.box && Math.abs(event.clientY - drag.y) >= 5)) return;
  drag.moved = true;
  if (drag.box) {
    [drag.box[2], drag.box[3]] = place(event);
    boxing = drag.box;
    dirty = true;
  } else if (drag.ruler) {
    const to = Math.max(0, Math.min(cycleAt(event), end));
    selecting = [Math.min(drag.from, to), Math.max(drag.from, to)];
    dirty = true;
  } else {
    setFollow(false);
    const by = (drag.x - event.clientX) / width * (drag.view[1] - drag.view[0]);
    setView(drag.view[0] + by, drag.view[1] + by);
  }
});
function release(event) {
  pointers.delete(event.pointerId);
  const it = drag;
  if (!it || (it.pinch && pointers.size)) return;
  drag = null;
  if (boxing) {
    // The instruments of the notes the box touches.
    const [a, b, c, d] = boxing, x0 = Math.min(a, c), x1 = Math.max(a, c), y0 = Math.min(b, d), y1 = Math.max(b, d);
    boxing = null;
    group.clear();
    for (const [hx0, hy0, hx1, hy1, index] of hits) if (hx0 <= x1 && hx1 >= x0 && hy0 <= y1 && hy1 >= y0 && score.notes[index][PATCH] >= 0) group.add(score.notes[index][PATCH]);
    instrument = -1; selected = -1;
    showInstruments(); showNote(); updateButtons();
  } else if (selecting) { const range = selecting; selecting = null; setLoop(range); }
  else if (event.type === 'pointerup' && !it.pinch && !it.moved) {
    const index = clicked = it.ruler ? -1 : noteUnder(event);
    // A note is looked at without moving away from what is heard.
    if (index >= 0) select(index); else jump(cycleAt(event), true);
  }
  dirty = true;
}
el.lanes.addEventListener('pointerup', release);
el.lanes.addEventListener('pointercancel', release);
el.lanes.addEventListener('dblclick', () => { if (score && score.notes[clicked]) jump(score.notes[clicked][START]); });
el.lanes.addEventListener('pointerleave', () => { el.tip.hidden = true; });

function hover(event) {
  if (event.pointerType === 'touch' || !end) return;
  const [px, py] = place(event), cycle = cycleAt(event), index = noteUnder(event);
  let text = '';
  if (px > GUTTER && cycle <= end && py > RULER) {
    const { lanes, bottom, strip } = layout(el.lanes.clientHeight);
    if (index >= 0) {
      const note = score.notes[index], patch = score.patches[note[PATCH]];
      text = (note[ROOT] < 0 ? 'No MIDI note' : noteName(heardRoot(note)) + ', MIDI ' + heardRoot(note) + (shiftOf(note) ? ' (' + noteName(note[ROOT]) + ' transposed ' + signed(shiftOf(note)) + ')' : '') + (note[CENTS] ? ', ' + signed(note[CENTS]) + ' cents' : '')) + (noise[index] ? ' (noise)' : '') + '\n' + (patch ? patch.name : 'no instrument') + ', voice ' + (note[VOICE] + 1) + '\n' + milliseconds(note[END] - note[START]);
    } else if (py > bottom + strip) {
      const lane = Object.values(lanes).find((it) => py >= it.line && py < it.line + it.height);
      const { registers } = registersAt(cycle), voices = (words) => [0, 1, 2].map((v) => 'voice ' + (v + 1) + ': ' + words(v)).join('\n');
      if (lane?.key === 'envelope') text = voices((v) => { const level = envelopeAt(v, cycle); return level < 0 ? 'not known yet' : level + ' of 255'; });
      else if (lane?.key === 'pulse') text = voices((v) => registers[v * 7 + 4] & 0x40 ? ((registers[v * 7 + 2] | (registers[v * 7 + 3] & 15) << 8) / 40.95).toFixed(1) + ' %' : 'no pulse');
      else if (lane?.key === 'cutoff') text = 'cutoff ' + (registers[22] << 3 | registers[21] & 7) + ' of 2047\nresonance ' + (registers[23] >> 4) + '\n' + modeText(registers[24]);
      else if (lane?.key === 'volume') text = 'volume ' + (registers[24] & 15) + ' of 15';
      else if (lane?.key === 'cpu' && frameCount) {
        const frame = frameAt(cycle), took = busyCycles(frame);
        text = take ? 'The extracted notes run no code of the tune.' : took.toLocaleString('en') + ' of ' + Math.round(callLength(frame)).toLocaleString('en') + ' cycles, ' + (busy(frame) * 100).toFixed(1) + ' %' + (about && about.host === 'RSID' ? '\nall the time the CPU was not waiting for an interrupt' : '\nthe call of the player');
      } else if (lane?.key === 'writes') {
        const near = writeAfter(cycle), reach = 5 * (view[1] - view[0]) / (el.lanes.clientWidth - GUTTER);
        const i = [near - 1, near].filter((k) => k >= 0 && k < writeCount).sort((a, b) => Math.abs(writes[a * 2] - cycle) - Math.abs(writes[b * 2] - cycle))[0];
        if (i !== undefined && Math.abs(writes[i * 2] - cycle) < reach) {
          const register = writes[i * 2 + 1] & 255, value = writes[i * 2 + 1] >> 8;
          text = hex(0xD400 + register, 4) + ' = ' + hex(value) + (register < 21 ? ', voice ' + (Math.floor(register / 7) + 1) : '') + '\n' + meaning(register, value) + '\ncycle ' + writes[i * 2].toLocaleString('en');
        }
      }
    }
  }
  el.lanes.style.cursor = index >= 0 ? 'pointer' : boxTool ? 'crosshair' : '';
  el.tip.hidden = !text;
  if (!text) return;
  el.tip.textContent = text;
  const card = el.tip.parentNode.getBoundingClientRect(), width = el.tip.offsetWidth;
  el.tip.style.left = Math.min(event.clientX - card.left + 14, card.width - width - 8) + 'px';
  el.tip.style.top = event.clientY - card.top + 16 + 'px';
}

el.lanes.addEventListener('wheel', (event) => {
  if (!end) return;
  if (event.ctrlKey || event.metaKey) {
    event.preventDefault();
    zoom(Math.exp(Math.max(-60, Math.min(60, event.deltaY)) * 0.006), cycleAt(event));
  } else if (event.shiftKey || Math.abs(event.deltaX) > Math.abs(event.deltaY)) {
    event.preventDefault();
    setFollow(false);
    const by = (event.deltaX || event.deltaY) / (el.lanes.clientWidth - GUTTER) * (view[1] - view[0]);
    setView(view[0] + by, view[1] + by);
  }
}, { passive: false });

let overviewDrag = false;
const overviewTo = (event) => {
  const box = el.overview.getBoundingClientRect(), at = (event.clientX - box.left) / box.width * overviewLength(), length = view[1] - view[0];
  setFollow(false);
  setView(at - length / 2, at + length / 2);
};
el.overview.addEventListener('pointerdown', (event) => { if (end && !event.button) { overviewDrag = true; el.overview.setPointerCapture(event.pointerId); overviewTo(event); } });
el.overview.addEventListener('pointermove', (event) => { if (overviewDrag) overviewTo(event); });
for (const type of ['pointerup', 'pointercancel']) el.overview.addEventListener(type, () => { overviewDrag = false; });

const toggle = () => playing ? pause() : play();
const toggleLoop = () => setLoop(loop ? null : [Math.max(0, view[0]), Math.min(view[1], end)]);
// One call of the player back or on: where its last write has been made.
function stepCall(direction) {
  const index = Math.max(0, Math.min(frameAt(cursor) + direction, frameCount - 1));
  jump(index + 1 < frameCount ? frameCycle(index + 1) - 1 : end);
}

document.addEventListener('keydown', (event) => {
  if (!end || event.defaultPrevented || event.ctrlKey || event.metaKey || event.altKey) return;
  // Keys in the instrument editor are its own.
  if (event.target.closest?.('dialog.editWindow')) return;
  const tag = event.target.tagName;
  if (/^(INPUT|SELECT|TEXTAREA)$/.test(tag)) return;
  if (event.code === 'Space' && tag !== 'BUTTON' && tag !== 'A') toggle();
  else if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
    const direction = event.key === 'ArrowLeft' ? -1 : 1;
    if (playing || event.shiftKey) jump(position() + direction * CLOCK * (event.shiftKey ? 5 : 1)); else stepCall(direction);
  } else if (event.key === '+' || event.key === '=') zoom(0.6);
  else if (event.key === '-') zoom(1 / 0.6);
  else if (event.key === '0') setView(0, overviewLength());
  else if (event.key === 'Home' && event.target === el.lanes) jump(0);
  else if (event.key === 'n' || event.key === 'b') stepNote(event.key === 'n' ? 1 : -1);
  else if (event.key === 'l') toggleLoop();
  else if (event.key === 'Escape' && group.size) { group.clear(); showGroup(); }
  else if (event.key === 'm' && score) {
    const index = instrument >= 0 ? instrument : selected >= 0 ? score.notes[selected][PATCH] : -1;
    if (index >= 0) muteInstrument(index);
  }
  else return;
  event.preventDefault();
});

el.play.addEventListener('click', toggle);
el.loop.addEventListener('click', toggleLoop);
el.chip0.addEventListener('click', () => { chipChosen = true; setChip(0); });
el.chip1.addEventListener('click', () => { chipChosen = true; setChip(1); });
[...el.sids.children].forEach((button, chip) => button.addEventListener('click', () => setShown(chip)));
el.take0.addEventListener('click', () => setTake(0));
el.take1.addEventListener('click', () => setTake(1));
el.byInstrument.addEventListener('click', () => { byVoice = false; updateButtons(); dirty = true; });
el.byVoice.addEventListener('click', () => { byVoice = true; updateButtons(); dirty = true; });
el.zoomIn.addEventListener('click', () => zoom(0.6));
el.zoomOut.addEventListener('click', () => zoom(1 / 0.6));
el.zoomAll.addEventListener('click', () => { setFollow(false); setView(0, overviewLength()); });
el.follow.addEventListener('click', () => { setFollow(!following); if (following) reveal(position()); });
el.volume.addEventListener('input', () => { if (gain) gain.gain.value = el.volume.value / 100; keyboard?.volume(el.volume.value / 100); });
$('wide').addEventListener('input', () => { if (wide) wide.gain.setTargetAtTime(wideGain(), context.currentTime, 0.02); });
el.noteBack.addEventListener('click', () => stepNote(-1));
el.noteOn.addEventListener('click', () => stepNote(1));
el.noteLoop.addEventListener('click', () => {
  const note = score.notes[selected];
  // A loop is at least a tenth of a second.
  setLoop([note[START], Math.max(note[END], note[START] + CLOCK / 9)]);
});

// ---- export ----

// By the panel's wasm (lab-worker.js), fetched when it is first wanted. Its worker is not
// one of the recording's: it goes on if another tune is opened, with the tune it was given.
let panelModule = null;
let exporting = false;
const exportSay = (text) => { el.exportStatus.textContent = text; };

async function runExport() {
  if (!tune || !about || exporting) return;
  exporting = true;
  updateButtons();
  const { name } = tune, bytes = tune.sid ?? tune.bytes, which = song, length = Number(el.length.value);
  const extras = el.withSound.checked * 1 | el.withReaper.checked * 2 | el.withSamples.checked * 4 | el.withAbleton.checked * 8;
  exportSay('Exporting');
  let it = null;
  try {
    if (!panelModule) {
      const answer = await fetch('undead_sid.wasm?v=' + VERSION);
      if (!answer.ok) throw new Error('undead_sid.wasm: ' + answer.status);
      panelModule = await WebAssembly.compile(await answer.arrayBuffer());
    }
    const made = await new Promise((resolve, reject) => {
      it = new Worker('lab-worker.js?v=' + VERSION);
      it.onerror = (e) => reject(new Error(e.message || 'a worker could not start'));
      it.onmessage = ({ data: m }) => {
        if (m.type === 'progress') exportSay(m.progress < 1 ? 'Exporting: ' + Math.round(m.progress * 100) + ' %' : 'Exporting: packing');
        else if (m.type === 'archive') resolve(m);
        else if (m.type === 'failed') reject(new Error(m.text));
      };
      it.postMessage({ module: panelModule, job: 'export', tune: bytes, song: which, seconds: length, extras });
    });
    const base = name.replace(/\.[^.]*$/, '').replace(/[^A-Za-z0-9-]+/g, '_').replace(/^_+|_+$/g, '').slice(0, 40) || 'tune';
    const link = make('a', { href: URL.createObjectURL(new Blob([made.archive], { type: 'application/zip' })), download: base + (which ? '-' + (which + 1) : '') + '-undeadsid.zip' });
    document.body.append(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(link.href), 60000);
    exportSay(made.summary + ': ' + link.download);
  } catch (err) {
    exportSay('Not exported: ' + err.message);
  } finally {
    if (it) it.terminate();
    exporting = false;
    updateButtons();
  }
}
el.exportRun.addEventListener('click', runExport);
el.exportOpen.addEventListener('click', () => {
  el.exportBar.hidden = !el.exportBar.hidden;
  el.exportOpen.setAttribute('aria-expanded', String(!el.exportBar.hidden));
});

// ---- files ----

// The tune outlives a reload: it is kept in this tab's session storage, which the browser
// empties when the tab closes. The front page keeps its tune under the same key in the
// same form (player.js), so the two pages hand it to each other. LAB_KEY holds which song
// and length were open, and of which tune.
const STORE_KEY = 'undead-sid.tune', LAB_KEY = 'undead-sid.lab';
function remember(kept) {
  try {
    if (!kept) { sessionStorage.removeItem(STORE_KEY); sessionStorage.removeItem(LAB_KEY); return; }
    let binary = '';
    for (let i = 0; i < kept.bytes.length; i += 0x8000) binary += String.fromCharCode(...kept.bytes.subarray(i, i + 0x8000));
    sessionStorage.setItem(STORE_KEY, JSON.stringify({ name: kept.name, data: btoa(binary) }));
    sessionStorage.setItem(LAB_KEY, JSON.stringify({ name: kept.name, size: kept.bytes.length, song, length: el.length.value, lengths: kept.lengths || undefined }));
  } catch (err) {
    // No storage, or no room in it: the tune is simply not there after a reload.
    try { sessionStorage.removeItem(STORE_KEY); } catch (err2) { /* no storage at all */ }
  }
}

// The tune is taken out of the storage while it is opened and put back when that has gone
// well (onTrace) or the page is left alive. One that stops the browser is not opened again.
addEventListener('pagehide', () => { if (tune && about) remember(tune); });

function recall() {
  try {
    const kept = JSON.parse(sessionStorage.getItem(STORE_KEY) || 'null');
    sessionStorage.removeItem(STORE_KEY);
    if (!kept || typeof kept.name !== 'string' || typeof kept.data !== 'string') return;
    const bytes = Uint8Array.from(atob(kept.data), (c) => c.charCodeAt(0));
    const was = JSON.parse(sessionStorage.getItem(LAB_KEY) || 'null');
    let wanted, lengths = null;
    if (was && was.name === kept.name && was.size === bytes.length) {
      if (typeof was.length === 'string') lengthPicked = was.length;
      if (Number.isInteger(was.song) && was.song >= 0) wanted = was.song;
      if (Array.isArray(was.lengths)) lengths = was.lengths.map(String);
    }
    open(bytes, kept.name, wanted, null, false, lengths);
  } catch (err) { /* nothing kept, or not readable: start as a fresh page */ }
}

function forget() {
  opening++;
  pause();
  clearRecording();
  remember(null);
  tune = null;
  cursor = 0; loop = null; selected = -1; instrument = -1;
  el.bench.hidden = el.mix.hidden = true;
  el.empty.hidden = false;
  el.exportBar.hidden = true;
  el.exportOpen.setAttribute('aria-expanded', 'false');
  el.songs.hidden = true;
  el.title.textContent = 'No tune open';
  el.by.textContent = 'Files stay in your browser.';
  el.time.textContent = clock(0);
  say('');
  updateButtons();
}
el.forget.addEventListener('click', forget);
for (const percent of [25, 50, 75, 90, 100, 110, 125, 150, 200, 300, 400]) el.speed.append(make('option', { value: String(percent / 100), textContent: percent + ' %' }));
for (let semitones = 12; semitones >= -12; semitones--) el.pitch.append(make('option', { value: String(semitones), textContent: (semitones > 0 ? '+' : '') + semitones }));
el.speed.addEventListener('change', () => setSpeed(Number(el.speed.value)));
$('restart').addEventListener('click', () => { setFollow(true); jump(0); });
el.pitch.addEventListener('change', () => { pitch = Number(el.pitch.value); editsChanged(); });
el.editsOff.addEventListener('click', noEdits);
showEdits();

// Of files dropped or chosen together: Sidplayer music and the .str file of its name, or the
// first file alone.
let joinMus = null;
function pairOf(files) {
  const all = [...files || []], base = (file) => file.name.replace(/\.[^.]*$/, '').toLowerCase();
  const mus = all.find((file) => /\.mus$/i.test(file.name)), second = mus && all.find((file) => /\.str$/i.test(file.name) && base(file) === base(mus));
  return second ? [mus, second] : [all[0]];
}
async function openFile(file, second) {
  if (!file) return;
  if (file.size > (/\.sidsong$/i.test(file.name) ? SONG_MAX : 131072) || second?.size > 131072) return say('That file is too large to be a tune.', true);
  let bytes = new Uint8Array(await file.arrayBuffer());
  if (second && joinMus) bytes = joinMus(bytes, new Uint8Array(await second.arrayBuffer())) || bytes;
  open(bytes, file.name);
  folder?.opened(bytes, file.name);
}
async function openDemo(name) {
  try {
    const answer = await fetch('demo/' + name + '?v=' + VERSION);
    if (!answer.ok) throw new Error(answer.status);
    open(new Uint8Array(await answer.arrayBuffer()), name);
  } catch (err) { say(name + ' could not be fetched: ' + err.message, true); }
}
el.open.addEventListener('click', () => el.file.click());
el.file.addEventListener('change', () => { const picked = pairOf(el.file.files); if (!folder?.file(picked[0])) openFile(...picked); el.file.value = ''; });
for (const button of document.querySelectorAll('[data-demo]')) button.addEventListener('click', () => { button.blur(); openDemo(button.dataset.demo); });
// lab.html#s=kite_circuit, as the front page links it: one of the page's own demos, opened at
// once. The address's part after # is read as parameters, so that others can join it.
{
  const asked = new URLSearchParams(location.hash.slice(1)).get('s') + '.sid';
  if ([...document.querySelectorAll('[data-demo]')].some((button) => button.dataset.demo === asked)) openDemo(asked);
}
el.songBack.addEventListener('click', () => open(tune.bytes, tune.name, song - 1, machine));
el.songOn.addEventListener('click', () => open(tune.bytes, tune.name, song + 1, machine));
// Another machine is another run of the tune's code: the recording is made again.
for (const [button, ntsc] of [[el.machine0, false], [el.machine1, true]]) {
  button.addEventListener('click', () => { if (tune && (machine ?? fileNtsc(tune.bytes)) !== ntsc) { lengthPicked = el.length.value; open(tune.bytes, tune.name, song, ntsc, playing); } });
}
el.length.addEventListener('change', () => { if (tune) { lengthPicked = el.length.value; open(tune.bytes, tune.name, song, machine, playing); } });
for (const type of ['dragenter', 'dragover']) document.addEventListener(type, (event) => { event.preventDefault(); el.lab.classList.add('drag'); });
for (const type of ['dragleave', 'drop']) document.addEventListener(type, (event) => { event.preventDefault(); if (type === 'drop' || !event.relatedTarget) el.lab.classList.remove('drag'); });
document.addEventListener('drop', (event) => { if (!folder?.dropped(event.dataTransfer)) openFile(...pairOf(event.dataTransfer.files)); });

// Tunes in a folder or a .zip on this computer.
let folder = null;
import('./lab-folder.js?v=' + VERSION)
  .then((made) => {
    // Its Open button takes the place of the page's own, which opens a file alone.
    md5Of = made.md5;
    joinMus = made.joined;
    restoreEdits();
    folder = made.start({
      make, icon, after: el.open, bar: $('tuneBar'), open, pickFile: () => el.file.click(),
      demos: [...document.querySelectorAll('#demos [data-demo]')].map((button) => [button.textContent.trim(), () => openDemo(button.dataset.demo)]),
    });
    el.open.hidden = true;
  })
  .catch((err) => say('The folder browser could not be loaded: ' + err.message, true));

// A keyboard that plays the tune's instruments as the plugin does (declared at the top).
import('./lab-keys.js?v=' + VERSION)
  .then((made) => {
    keyboard = made.start({
      els: { card: $('keysCard'), on: $('keysOn'), midi: $('keysMidi'), push: $('keysPush'), scale: $('keysScale'), root: $('keysRoot'), mode: $('keysMode'), down: $('keysDown'), up: $('keysUp'), base: $('keysBase'), what: $('keysWhat'), piano: $('piano') },
      grab: grainKey, shape: grainShape, wheel: grainWheel, slide: grainSlide, loud: midiVolume,
      model: () => mos8580,
      volume: () => el.volume.value / 100,
      // As a click on it in the list does.
      first: () => {
        if (!score?.patches.length) return;
        instrument = 0;
        if (selected >= 0 && score.notes[selected][PATCH] !== instrument) selected = -1;
        showInstruments(); showNote(); updateButtons(); dirty = true;
      },
      // As a click in the list, by places from the instrument chosen (the selected note's when
      // none is), stopping at the list's ends.
      step: (by) => {
        if (!score?.patches.length) return;
        const now = instrument >= 0 ? instrument : selected >= 0 ? score.notes[selected][PATCH] : -1;
        instrument = now < 0 ? (by > 0 ? 0 : score.patches.length - 1) : Math.max(0, Math.min(score.patches.length - 1, now + by));
        if (selected >= 0 && score.notes[selected][PATCH] !== instrument) selected = -1;
        showInstruments(); showNote(); updateButtons(); dirty = true;
        el.instruments.querySelector('button.name[aria-pressed="true"]')?.scrollIntoView({ block: 'nearest' });
      },
      // Not while the grains sound: what is heard then is theirs, and the graphs are of that,
      // also when the keyboard's chip still has an envelope up from a note before.
      chip: (registers, envelopes) => { live = registers && !grains && !grainsMaking ? { registers: Uint8Array.from(registers), envelopes: Uint8Array.from(envelopes) } : null; dirty = true; },
    });
    keyboard.edit(edit);
    if (instrumentsMade) keyboard.instruments(instrumentsMade);
    // Edits restored before the keyboard was there.
    for (const [index, { line }] of Object.entries(edits)) { const played = playLine(line); if (!played.error) keyboard.replace(Number(index), played.sound); }
    keysChoose();
  })
  .catch((err) => say('The keyboard could not be loaded: ' + err.message, true));

// The instrument editor (declared at the top).
import('./lab-edit.js?v=' + VERSION)
  .then((made) => { editor = made; restoreEdits(); showNote(); })
  .catch((err) => say('The instrument editor could not be loaded: ' + err.message, true));

// The list an earlier, never public way of browsing kept in this browser.
try { caches.delete('undead-sid.hvsc').catch(() => {}); } catch (err) { /* no cache storage here */ }

recall();
