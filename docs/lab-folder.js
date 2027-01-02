// The lab's browser for tunes on the visitor's own computer: a folder of .sid files, such as
// an unpacked High Voltage SID Collection, or a .zip of one. Everything is read in the
// browser; nothing is fetched or uploaded.
const { panel, spoken } = await import('./lab-browse.js' + new URL(import.meta.url).search);

const DB = 'undead-sid.folder';
const LENGTHS = /(^|\/)songlengths\.md5$/i;
const KEEP = 2000, TUNE = 'tune', allTunes = () => IDBKeyRange.bound([TUNE], [TUNE, []]);
// A tune: a .sid file, or Sidplayer music (.mus).
const TUNE_FILE = /\.(sid|mus)$/i;
// The second file of Sidplayer music for six voices: listed to be found beside its .mus file, never shown.
const SECOND = /\.str$/i;
const wanted = (name) => TUNE_FILE.test(name) || SECOND.test(name) || LENGTHS.test(name);

// What is kept in this browser: the list of the folder read last ('list': its name, how it
// was come by and a line per tune), where the browser has such a thing a way back to the
// folder itself ('folder'), and the tunes opened from any list (under 'tune' and their MD5,
// their bytes; 'opened', by MD5, when each was last opened, its path and its lengths), so that
// those open after a reload without the folder, and are found in another list. At most KEEP
// tunes: the ones opened longest ago go first.
function kept(run) {
  return new Promise((resolve) => {
    try {
      const asked = indexedDB.open(DB, 1);
      asked.onupgradeneeded = () => asked.result.createObjectStore('kept');
      asked.onerror = () => resolve(null);
      asked.onsuccess = () => {
        const tx = asked.result.transaction('kept', 'readwrite'), did = run(tx.objectStore('kept'));
        tx.oncomplete = () => { asked.result.close(); resolve(did.result ?? null); };
        tx.onerror = tx.onabort = () => { asked.result.close(); resolve(null); };
      };
    } catch (err) { resolve(null); }
  });
}

// MD5, as the collection's Songlengths.md5 gives it for each tune: kept tunes go by it, so that
// one is found again in another folder or under another path.
const SHIFTS = [7, 12, 17, 22, 5, 9, 14, 20, 4, 11, 16, 23, 6, 10, 15, 21];
const SINES = Array.from({ length: 64 }, (_, i) => Math.floor(Math.abs(Math.sin(i + 1)) * 2 ** 32) >>> 0);
export function md5(bytes) {
  const n = (((bytes.length + 8) >> 6) + 1) * 16, w = new Uint32Array(n);
  for (let i = 0; i < bytes.length; i++) w[i >> 2] |= bytes[i] << (i % 4 * 8);
  w[bytes.length >> 2] |= 0x80 << (bytes.length % 4 * 8);
  w[n - 2] = (bytes.length * 8) >>> 0;
  w[n - 1] = Math.floor(bytes.length / 0x20000000);
  const h = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];
  for (let o = 0; o < n; o += 16) {
    let [a, b, c, d] = h;
    for (let i = 0; i < 64; i++) {
      let f, g;
      if (i < 16) { f = (b & c) | (~b & d); g = i; }
      else if (i < 32) { f = (d & b) | (~d & c); g = (5 * i + 1) % 16; }
      else if (i < 48) { f = b ^ c ^ d; g = (3 * i + 5) % 16; }
      else { f = c ^ (b | ~d); g = (7 * i) % 16; }
      const s = SHIFTS[(i >> 4) * 4 + (i % 4)], t = (a + f + SINES[i] + w[o + g]) | 0;
      a = d; d = c; c = b; b = (b + ((t << s) | (t >>> (32 - s)))) | 0;
    }
    h[0] = (h[0] + a) | 0; h[1] = (h[1] + b) | 0; h[2] = (h[2] + c) | 0; h[3] = (h[3] + d) | 0;
  }
  return h.map((x) => [0, 8, 16, 24].map((s) => ((x >>> s) & 255).toString(16).padStart(2, '0')).join('')).join('');
}

// A tune opened, kept for later.
function keep(hash, data, about) {
  return kept((store) => {
    store.put({ data }, [TUNE, hash]);
    const read = store.get('opened');
    read.onsuccess = () => {
      const opened = read.result || {};
      opened[hash] = about;
      const hashes = Object.keys(opened).sort((a, b) => opened[a].at - opened[b].at);
      for (const old of hashes.slice(0, Math.max(0, hashes.length - KEEP))) { delete opened[old]; store.delete([TUNE, old]); }
      store.put(opened, 'opened');
    };
    return read;
  });
}
// Records of another form, as an earlier version of this page wrote them (a time by path), are
// dropped with their bytes.
async function keptOpened() {
  const opened = (await kept((store) => store.get('opened'))) || {};
  const bad = Object.keys(opened).filter((key) => !/^[0-9a-f]{32}$/.test(key) || typeof opened[key]?.path !== 'string' || typeof opened[key].at !== 'number');
  if (!bad.length) return opened;
  for (const key of bad) delete opened[key];
  await kept((store) => { for (const key of bad) store.delete([TUNE, key]); return store.put(opened, 'opened'); });
  return opened;
}
async function keptTune(hash) {
  const found = await kept((store) => store.get([TUNE, hash]));
  if (!found) throw new Error('it is no longer kept in this browser');
  return new Blob([found.data]);
}
const forgetTunes = () => kept((store) => { store.delete('opened'); return store.delete(allTunes()); });

// A tune's title, author and release ('1987 Ocean') from its file's head, or null for a file
// that is no tune. The panel searches them; they are read in the background once a list is
// taken and kept, by the tune's MD5 where the list gives it, else by its path, as 'index'
// ({ name: the list's, about: { key: [title, author, released] } }).
const HEAD = 0x76, latin = new TextDecoder('latin1');
function details(bytes) {
  if (bytes.length < HEAD) return null;
  const magic = latin.decode(bytes.subarray(0, 4));
  if (magic !== 'PSID' && magic !== 'RSID') return musDetails(bytes);
  const field = (at) => latin.decode(bytes.subarray(at, at + 32)).replace(/\0[\s\S]*$/, '').trim();
  return [field(0x16), field(0x36), field(0x56)];
}
// The same for Sidplayer music, a .mus file, from the whole file: the first three lines of
// the text after its three voices, which is what the lab shows for it. Null for
// anything else.
// Where Sidplayer music's text starts, or -1 for bytes that are none.
function musText(bytes) {
  if (bytes.length < 8) return -1;
  const lengths = [0, 1, 2].map((voice) => bytes[2 + 2 * voice] | bytes[3 + 2 * voice] << 8), start = 8 + lengths[0] + lengths[1] + lengths[2];
  if (lengths.some((length) => length < 2 || length % 2) || start > bytes.length) return -1;
  let at = 8;
  return lengths.some((length) => { at += length; return bytes[at - 2] === 0x01 && bytes[at - 1] === 0x4F; }) ? start : -1;
}
// A .mus file and the .str file beside it as one tune of six voices, the way `undead-sid`'s
// `mus_host::join` puts them: the first up to the zero that ends its text, then the second.
// Null if either is not Sidplayer music.
export function joined(mus, second) {
  const text = musText(mus);
  if (text < 0 || musText(second) < 0) return null;
  const zero = mus.indexOf(0, text), first = zero < 0 ? mus : mus.subarray(0, zero + 1);
  const out = new Uint8Array(first.length + (zero < 0 ? 1 : 0) + second.length);
  out.set(first);
  out.set(second, out.length - second.length);
  return out;
}
// The two files read and put together; the first alone if the second cannot be read or is none.
async function both(first, second) {
  const mus = await first();
  try { const made = joined(new Uint8Array(await mus.arrayBuffer()), new Uint8Array(await (await second()).arrayBuffer())); return made ? new Blob([made]) : mus; } catch (err) { return mus; }
}
function musDetails(bytes) {
  if (bytes.length < 8) return null;
  const lengths = [0, 1, 2].map((voice) => bytes[2 + 2 * voice] | bytes[3 + 2 * voice] << 8), start = 8 + lengths[0] + lengths[1] + lengths[2];
  if (lengths.some((length) => length < 2 || length % 2) || start > bytes.length) return null;
  let at = 8;
  if (!lengths.some((length) => { at += length; return bytes[at - 2] === 0x01 && bytes[at - 1] === 0x4F; })) return null;
  const lines = [''];
  for (let at = start; at < bytes.length && bytes[at]; at++) {
    const b = bytes[at];
    if (b === 0x0D) lines.push('');
    else if (b >= 0x20 && b <= 0x5A) lines[lines.length - 1] += String.fromCharCode(b);
    else if (b >= 0x61 && b <= 0x7A) lines[lines.length - 1] += String.fromCharCode(b - 0x20);
    else if (b >= 0xC1 && b <= 0xDA) lines[lines.length - 1] += String.fromCharCode(b - 0x80);
  }
  const said = lines.map((line) => line.trim().slice(0, 32)).filter(Boolean);
  return [said[0] || '', said[1] || '', said[2] || ''];
}
const indexKey = (tune) => tune.md5 || tune.path;

// Marks the tunes of a list that are kept: by their MD5 where the collection gives it, else by
// their path. Gives the kept tunes not in the list, which open from what is kept alone.
async function marks(tunes) {
  const opened = await keptOpened(), byPath = new Map(), found = new Set();
  for (const [hash, { path }] of Object.entries(opened)) byPath.set(path, hash);
  for (const tune of tunes) {
    const hash = tune.md5 ? (opened[tune.md5] ? tune.md5 : undefined) : byPath.get(tune.path);
    // A file opened on its own is matched by its MD5 alone.
    if (hash && !tune.md5 && opened[hash].loose) continue;
    tune.hash = hash;
    tune.kept = hash ? opened[hash].at : 0;
    if (hash) found.add(hash);
  }
  return Object.entries(opened).filter(([hash]) => !found.has(hash))
    .map(([hash, { at, path, lengths, about }]) => ({ path, lengths, about, kept: at, hash, get: () => keptTune(hash) }));
}

// Each way to a folder gives entries: { path, get() } with get resolving to a Blob.
// A folder the browser lets the page read where it lies (Chrome, Edge).
export async function walk(folder, path, out, tick) {
  for await (const [name, handle] of folder.entries()) {
    if (handle.kind === 'directory') await walk(handle, path + '/' + name, out, tick);
    else if (wanted(name)) { out.push({ path: path + '/' + name, get: () => handle.getFile() }); tick(); }
  }
}
// A folder dropped on the page.
async function walkDropped(entry, path, out, tick) {
  const reader = entry.createReader();
  for (;;) {
    const some = await new Promise((resolve, reject) => reader.readEntries(resolve, reject));
    if (!some.length) return;
    for (const one of some) {
      if (one.isDirectory) await walkDropped(one, path + '/' + one.name, out, tick);
      else if (wanted(one.name)) { out.push({ path: path + '/' + one.name, get: () => new Promise((resolve, reject) => one.file(resolve, reject)) }); tick(); }
    }
  }
}

// A .zip is read where it lies: its list from its end, then one file at a time.
export async function unzip(blob) {
  const tail = new DataView(await blob.slice(Math.max(0, blob.size - 65600)).arrayBuffer());
  let at = tail.byteLength - 22;
  while (at >= 0 && tail.getUint32(at, true) !== 0x06054b50) at--;
  if (at < 0) throw new Error('it is not a .zip file');
  let count = tail.getUint16(at + 10, true), size = tail.getUint32(at + 12, true), start = tail.getUint32(at + 16, true);
  if (count === 0xFFFF || size === 0xFFFFFFFF || start === 0xFFFFFFFF) {
    // A large one says where its real figures are.
    if (at < 20 || tail.getUint32(at - 20, true) !== 0x07064b50) throw new Error('its list of files could not be found');
    const where = Number(tail.getBigUint64(at - 12, true));
    const big = new DataView(await blob.slice(where, where + 56).arrayBuffer());
    count = Number(big.getBigUint64(32, true)); size = Number(big.getBigUint64(40, true)); start = Number(big.getBigUint64(48, true));
  }
  const list = new DataView(await blob.slice(start, start + size).arrayBuffer()), text = new TextDecoder();
  const out = [];
  for (let p = 0, i = 0; i < count && p + 46 <= list.byteLength && list.getUint32(p, true) === 0x02014b50; i++) {
    const method = list.getUint16(p + 10, true), names = list.getUint16(p + 28, true), extras = list.getUint16(p + 30, true);
    let packed = list.getUint32(p + 20, true), full = list.getUint32(p + 24, true), offset = list.getUint32(p + 42, true);
    const name = text.decode(new Uint8Array(list.buffer, p + 46, names));
    // Figures too large for their fields are in an extra one, in this order.
    for (let e = p + 46 + names, last = e + extras; e + 4 <= last; e += 4 + list.getUint16(e + 2, true)) {
      if (list.getUint16(e, true) !== 1) continue;
      let f = e + 4;
      if (full === 0xFFFFFFFF) { full = Number(list.getBigUint64(f, true)); f += 8; }
      if (packed === 0xFFFFFFFF) { packed = Number(list.getBigUint64(f, true)); f += 8; }
      if (offset === 0xFFFFFFFF) offset = Number(list.getBigUint64(f, true));
    }
    p += 46 + names + extras + list.getUint16(p + 32, true);
    if (name.endsWith('/')) continue;
    out.push({ path: '/' + name, async get() {
      const head = new DataView(await blob.slice(offset, offset + 30).arrayBuffer());
      if (head.byteLength < 30 || head.getUint32(0, true) !== 0x04034b50) throw new Error('the .zip is damaged');
      const from = offset + 30 + head.getUint16(26, true) + head.getUint16(28, true), data = blob.slice(from, from + packed);
      if (method === 0) return data;
      if (method !== 8) throw new Error('it is packed in a way this page does not read');
      return new Response(data.stream().pipeThrough(new DecompressionStream('deflate-raw'))).blob();
    } });
  }
  return out;
}

// The songs' lengths, if the collection's own list of them is there: its paths start at the
// folder its DOCUMENTS folder is in.
async function withLengths(entries) {
  const tunes = entries.filter((entry) => TUNE_FILE.test(entry.path)), list = entries.find((entry) => LENGTHS.test(entry.path));
  // Sidplayer music with a .str file of its name beside it opens as the two together.
  const seconds = new Map(entries.filter((entry) => SECOND.test(entry.path)).map((entry) => [entry.path.slice(0, -4).toLowerCase(), entry]));
  if (seconds.size) for (const tune of tunes) {
    const second = /\.mus$/i.test(tune.path) && seconds.get(tune.path.slice(0, -4).toLowerCase());
    if (!second) continue;
    const alone = tune.get;
    tune.second = second.path;
    tune.get = () => both(alone, second.get);
  }
  if (!list) return tunes;
  try {
    const root = list.path.slice(0, list.path.lastIndexOf('/', list.path.lastIndexOf('/') - 1)), lengths = new Map();
    let path = '';
    for (const line of (await (await list.get()).text()).split(/\r?\n/)) {
      if (line.startsWith('; /')) path = line.slice(2);
      else if (path && /^[0-9a-f]{32}=/i.test(line)) { lengths.set(root + path, line); path = ''; }
    }
    for (const tune of tunes) {
      const line = lengths.get(tune.path);
      if (line) { tune.md5 = line.slice(0, 32).toLowerCase(); tune.lengths = line.slice(33).trim().split(/\s+/); }
    }
  } catch (err) { /* without lengths, then */ }
  return tunes;
}

// A tune opened on its own, not from a list, is kept under this folder.
const LOOSE = '/Opened files/';

// demos: [name, open] for the tunes written for this project, always offered in the panel.
export function start({ make, icon, after, bar, open, pickFile, demos = [] }) {
  let stored;            // the list kept from last time, null for none, undefined until it is looked for
  let showing = false;   // whether that list is what the panel shows, with no way to its files yet
  let source = null;     // a folder dropped again for it
  let fresh = false;     // the visitor asked for another folder: what is dropped then is listed anew
  let busy = 0, taking = false, notice = '';   // notice: what the choices say in place of their usual line
  const picker = make('input', { type: 'file', className: 'sr-only', tabIndex: -1 });
  picker.webkitdirectory = true;
  picker.setAttribute('aria-hidden', 'true');
  const zipPicker = make('input', { type: 'file', className: 'sr-only', tabIndex: -1, accept: '.zip,application/zip' });
  zipPicker.setAttribute('aria-hidden', 'true');
  const other = make('button', { type: 'button', textContent: 'Folder or .zip', hidden: true, title: 'Choose another folder or .zip, or forget what is kept' });
  const oneFile = make('button', { type: 'button', textContent: 'Open a tune file', title: 'Open a .sid file, a .mus file of Sidplayer music, or a .sidsong song on its own. It is kept under "Kept".' });
  // The panel goes away, as it does when a tune of the list is picked.
  oneFile.addEventListener('click', () => { api.show(false); pickFile(); });

  const api = panel({
    make, icon, after, bar, open, id: 'folder', label: 'Tunes on this computer', text: 'Open', symbol: 'open',
    hint: 'Open a .sid, .mus or .sidsong file, a folder of tunes such as an unpacked High Voltage SID Collection, a .zip of tunes, or a tune kept in this browser. You can also drop a file, a folder or a .zip on the page.',
    searchLabel: 'Search the folder',
    about: ['The files are read on this computer by your browser and nothing is uploaded. The list of their names and the tunes you open are kept in this browser, so that a reload does not lose them, and the kept tunes stay under "Kept" when you choose another folder. The titles, authors and years in the tunes are read in the background and kept too, so that the search finds them; "Folder or .zip" has a way to forget them. A .sid file opened on its own is kept too, under "Kept". The High Voltage SID Collection can be downloaded from ',
      make('a', { href: 'https://www.hvsc.c64.org/downloads', textContent: 'its own site', target: '_blank', rel: 'noopener' }), ' as a .7z file: unpack it and choose the folder.'],
    // Not over a folder that is being read. The list from last time, if there is one.
    async load() {
      if (taking) return;
      if (stored === undefined) stored = await kept((store) => store.get('list'));
      if (taking) return;
      if (stored) await restore(); else if (!await keptAlone()) await choose();
    },
    reading: () => '',
    async read(tune) {
      const bytes = new Uint8Array(await (await tune.get()).arrayBuffer());
      const about = details(bytes);
      if (about) {
        api.details([[tune.path, about]]);
        if (index && index.name === stored?.name && !index.about[indexKey(tune)]) { index.about[indexKey(tune)] = about; saveIndex(); }
      }
      tune.kept = Date.now();
      tune.hash = md5(bytes);
      keep(tune.hash, bytes, { at: tune.kept, path: tune.path, lengths: tune.lengths.length ? tune.lengths : undefined, about: about || undefined });
      return bytes;
    },
    failed: (tune, err) => spoken(tune.name) + ' could not be read: ' + err.message + '.',
  });
  const demoButtons = demos.map(([name, play]) => {
    const node = make('button', { type: 'button', className: 'demo', title: name + ', a tune written for this project' }, icon('tune'), make('span', { textContent: name }));
    node.addEventListener('click', () => { api.show(false); play(); });
    return node;
  });
  api.head.append(oneFile, other, ...demoButtons, picker, zipPicker);

  // The details of a list's tunes: those kept are given at once, the others read, a few files
  // at a time, when the list's files can be read without asking. 'reachable' says so.
  let index = null, scanning = 0;
  const saveIndex = () => kept((store) => store.put(index, 'index'));
  async function scan(tunes, away, name, reachable) {
    const mine = ++scanning;
    if (!index || index.name !== name) {
      const was = await kept((store) => store.get('index'));
      if (mine !== scanning) return;
      index = was && was.name === name ? was : { name, about: {} };
    }
    const mineIndex = index, about = mineIndex.about;
    const known = [];
    for (const tune of tunes) if (about[indexKey(tune)]) known.push([tune.path, about[indexKey(tune)]]);
    for (const tune of away) if (tune.about) known.push([tune.path, tune.about]);
    api.details(known);
    const left = reachable ? tunes.filter((tune) => !about[indexKey(tune)]) : [];
    if (!left.length) return;
    let next = 0, done = 0, found = [], shown = 0, saved = performance.now();
    const say = () => api.progress('Reading the titles, authors and years: ' + done.toLocaleString('en') + ' of ' + left.length.toLocaleString('en') + '.');
    say();
    const one = async () => {
      while (next < left.length && mine === scanning) {
        const tune = left[next++];
        try {
          // Sidplayer music has its text at its end, and is small: read whole.
          const whole = await tune.get(), head = details(new Uint8Array(await (/\.mus$/i.test(tune.path) ? whole : whole.slice(0, HEAD)).arrayBuffer()));
          about[indexKey(tune)] = head || ['', '', ''];
          if (head) found.push([tune.path, head]);
        } catch (err) { /* not read now: tried again next time */ }
        done++;
        if (performance.now() - shown > 300) {
          shown = performance.now();
          api.details(found); found = [];
          say();
        }
        if (performance.now() - saved > 10000) { saved = performance.now(); kept((store) => store.put(mineIndex, 'index')); }
      }
    };
    await Promise.all(Array.from({ length: 8 }, one));
    api.details(found, true);
    kept((store) => store.put(mineIndex, 'index'));
    if (mine === scanning) api.progress('');
  }

  // Lists what a way to a folder finds, and shows it.
  const AGAIN = ' on the page once more: a browser does not let a page read a folder again after a reload';
  // A tune of the list kept from last time, by its path.
  async function later(path, hash) {
    const { name, kind } = stored;
    if (hash) return keptTune(hash);
    if (kind === 'picked') {
      const root = await kept((store) => store.get('folder'));
      if (!root) throw new Error('the way to ' + name + ' was not kept');
      if (await root.queryPermission({ mode: 'read' }) !== 'granted' && await root.requestPermission({ mode: 'read' }) !== 'granted') throw new Error('the browser was not allowed to read ' + name);
      const parts = path.slice(1).split('/');
      let folder = root;
      for (const part of parts.slice(0, -1)) folder = await folder.getDirectoryHandle(part);
      return (await folder.getFileHandle(parts.at(-1))).getFile();
    }
    if (source) {
      // A folder at a time: not every browser takes a path of several.
      const parts = path.slice(1).split('/');
      let folder = source;
      for (const part of parts.slice(0, -1)) folder = await new Promise((resolve, reject) => folder.getDirectory(part, {}, resolve, reject));
      const entry = await new Promise((resolve, reject) => folder.getFile(parts.at(-1), {}, resolve, reject));
      return new Promise((resolve, reject) => entry.file(resolve, reject));
    }
    throw new Error(kind === 'zip' ? 'choose ' + name + ' again first' : 'drop the folder ' + name + AGAIN);
  }
  // With no list, the kept tunes alone, if there are any: true when they are shown.
  async function keptAlone() {
    const away = await marks([]);
    if (!away.length) return false;
    other.hidden = false;
    api.list([], 'Kept tunes', true, away);
    scan([], away, '', false);
    return true;
  }

  async function restore() {
    const { name, kind, text } = stored;
    showing = kind !== 'picked' && !source;
    const tunes = text.split('\n').map((line) => {
      const [path, lengths, hash, second] = line.split('\t');
      return { path, lengths: lengths ? lengths.split(' ') : undefined, md5: hash || undefined, second: second || undefined, get() { return second ? both(() => later(path, this.hash), () => later(second)) : later(path, this.hash); } };
    });
    const away = await marks(tunes);
    other.hidden = false;
    api.list(tunes, name, showing, away);
    // A picked folder is read again without asking only if the browser still allows it.
    let reachable = Boolean(source);
    if (kind === 'picked') {
      const root = await kept((store) => store.get('folder'));
      try { reachable = Boolean(root) && await root.queryPermission({ mode: 'read' }) === 'granted'; } catch (err) { reachable = false; }
    }
    scan(tunes, away, name, reachable);
    if (showing) api.say('This is the list kept from last time. The tunes marked "kept", all of them under "Kept", open as they are; to open the others, ' + (kind === 'zip' ? 'choose ' + name + ' again with "Folder or .zip".' : 'drop the folder ' + name + AGAIN + '.'));
  }

  async function take(name, kind, find) {
    const mine = ++busy, found = [];
    let last = 0;
    taking = true; notice = ''; fresh = false;
    api.choices();
    api.show(true);
    api.say('Reading ' + name + '.');
    const tick = () => {
      if (mine !== busy || performance.now() - last < 200) return;
      last = performance.now();
      api.say('Reading ' + name + ': ' + found.length.toLocaleString('en') + ' files so far.');
    };
    try {
      await find(found, tick);
      const tunes = await withLengths(found);
      if (mine !== busy) return;
      if (!tunes.length) throw new Error('there is no .sid or .mus file in it');
      taking = false; showing = false; source = null;
      other.hidden = false;
      const away = await marks(tunes);
      api.say('');
      api.list(tunes, name, false, away);
      scan(tunes, away, name, true);
      stored = { name, kind, text: tunes.map((tune) => [tune.path, (tune.lengths || []).join(' '), tune.md5 || '', tune.second || ''].join('\t').replace(/\t+$/, '')).join('\n') };
      kept((store) => store.put(stored, 'list'));
    } catch (err) {
      if (mine !== busy) return;
      taking = false;
      await choose();
      api.say(name + ' could not be read: ' + err.message + '.');
    }
  }

  const takeFolder = (folder) => take(folder.name, 'picked', (found, tick) => walk(folder, '', found, tick));
  const takeDropped = (entry) => take(entry.name, 'dropped', (found, tick) => walkDropped(entry, '', found, tick));
  const takeFiles = (files) => take(files[0].webkitRelativePath.split('/')[0], 'dropped', async (found) => {
    for (const file of files) if (wanted(file.name)) found.push({ path: file.webkitRelativePath.slice(file.webkitRelativePath.indexOf('/')), get: async () => file });
  });
  const takeZip = (file) => take(file.name, 'zip', async (found) => {
    let inside = await unzip(file);
    // The collection is handed out as a .zip in a .zip: the inner one is unpacked to memory.
    const inner = inside.filter((entry) => /\.zip$/i.test(entry.path));
    if (!inside.some((entry) => TUNE_FILE.test(entry.path)) && inner.length === 1) {
      api.say('Unpacking ' + inner[0].path.slice(1) + ' inside ' + file.name + '.');
      inside = await unzip(await inner[0].get());
    }
    for (const entry of inside) if (wanted(entry.path)) found.push(entry);
  });

  async function pickFolder() {
    if (!window.showDirectoryPicker) return picker.click();
    let folder;
    try { folder = await window.showDirectoryPicker({ id: 'sid', mode: 'read' }); } catch (err) { return; }   // closed without a choice
    kept((store) => store.put(folder, 'folder'));
    takeFolder(folder);
  }

  async function choose() {
    const choice = (symbol, words, act) => { const node = make('button', { type: 'button', className: 'folder' }, icon(symbol), make('span', { textContent: words })); node.addEventListener('click', act); return node; };
    // Without a folder picker, a browser has only its upload control: it warns about an upload and
    // lists every file before the page gets any. A dropped folder is read without either.
    const picks = Boolean(window.showDirectoryPicker);
    const nodes = [choice('open', picks ? 'Choose a folder' : 'Choose a folder (slower)', pickFolder), choice('library', 'Choose a .zip file', () => zipPicker.click())];
    if (stored) nodes.unshift(choice('open', 'Open ' + stored.name + ' again', () => { fresh = false; restore(); }), choice('remove', 'Forget ' + stored.name, async () => {
      scanning++; index = null;
      api.progress('');
      await kept((store) => { store.delete('list'); store.delete('index'); return store.delete('folder'); });
      stored = null; source = null;
      choose();
    }));
    const count = Object.keys(await keptOpened()).length;
    if (count && !stored) nodes.unshift(choice('kept', 'The ' + (count === 1 ? 'kept tune' : count.toLocaleString('en') + ' kept tunes'), () => keptAlone()));
    if (count) nodes.push(choice('remove', 'Forget the ' + (count === 1 ? 'kept tune' : count.toLocaleString('en') + ' kept tunes'), async () => {
      await forgetTunes();
      // The list shown loses its marks, and the kept tunes it lacks.
      if (stored) await restore();
      choose();
    }));
    // The kept tunes can be searched from here too: with no list, they are one.
    if (!stored) {
      const away = await marks([]);
      if (away.length) { api.list([], 'Kept tunes', false, away); scan([], away, '', false); } else api.reset();
    }
    showing = false;
    other.hidden = true;
    api.choices(...nodes);
    api.say(notice || (picks ? 'Any folder with .sid files in it or in folders below it. A large collection takes a few seconds to list. You can also drop a folder on the page.'
      : 'Drop a folder with .sid files anywhere on this page: that is the quick way in this browser. If you choose one with the button, the browser asks whether to upload its files and takes a while to list a large collection; nothing leaves this computer either way.'));
  }

  other.addEventListener('click', () => { busy++; taking = false; fresh = true; choose(); });
  picker.addEventListener('change', () => { if (picker.files.length) takeFiles([...picker.files]); picker.value = ''; });
  zipPicker.addEventListener('change', () => { if (zipPicker.files.length) takeZip(zipPicker.files[0]); zipPicker.value = ''; });

  // For what is dropped on the page or opened as a file: true when it was one for here.
  return {
    // A tune opened on its own: kept, and shown with the kept ones.
    opened(bytes, name) {
      const about = details(bytes);
      if (!about) return;
      const hash = md5(bytes), at = Date.now(), path = LOOSE + name;
      // With no list, the kept tunes are the list.
      keep(hash, bytes, { at, path, loose: true, about }).then(() => { if (!stored && !taking) keptAlone(); });
      api.kept({ path, kept: at, hash, about, get: () => keptTune(hash) });
    },
    dropped(transfer) {
      const entry = transfer.items?.[0]?.webkitGetAsEntry?.();
      if (entry?.isDirectory) {
        // The folder of the list kept from last time: its files can be read again, with no new
        // listing. Whether there is such a list may still have to be looked up.
        (async () => {
          if (stored === undefined) stored = await kept((store) => store.get('list'));
          if (!fresh && !taking && stored && stored.kind === 'dropped' && entry.name === stored.name) {
            source = entry;
            await restore();
            api.show(true);
            api.say(entry.name + ' can be read again: pick a tune.');
          } else takeDropped(entry);
        })();
        return true;
      }
      return this.file(transfer.files[0]);
    },
    file(file) {
      // Not read here: say so, in place of taking it for a tune.
      if (file && /\.(7z|rar)$/i.test(file.name)) { notice = file.name + ' is not read by this page: unpack it and choose the folder.'; api.show(true); choose(); return true; }
      if (!file || !/\.zip$/i.test(file.name)) return false;
      takeZip(file);
      return true;
    },
  };
}
