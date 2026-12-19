// The lab's browser for tunes on the visitor's own computer: a folder of .sid files, such as
// an unpacked High Voltage SID Collection, or a .zip of one. Everything is read in the
// browser; nothing is fetched or uploaded.
const { panel, spoken } = await import('./lab-browse.js' + new URL(import.meta.url).search);

const DB = 'undead-sid.folder';
const LENGTHS = /(^|\/)songlengths\.md5$/i;
const wanted = (name) => /\.sid$/i.test(name) || LENGTHS.test(name);

// What is kept in this browser: the list of the folder read last ('list': its name, how it
// was come by and a line per tune) and, where the browser has such a thing, a way back to the
// folder itself ('folder'). Never the tunes.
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
  const tunes = entries.filter((entry) => /\.sid$/i.test(entry.path)), list = entries.find((entry) => LENGTHS.test(entry.path));
  if (!list) return tunes;
  try {
    const root = list.path.slice(0, list.path.lastIndexOf('/', list.path.lastIndexOf('/') - 1)), lengths = new Map();
    let path = '';
    for (const line of (await (await list.get()).text()).split(/\r?\n/)) {
      if (line.startsWith('; /')) path = line.slice(2);
      else if (path && /^[0-9a-f]{32}=/i.test(line)) { lengths.set(root + path, line.slice(33).trim().split(/\s+/)); path = ''; }
    }
    for (const tune of tunes) tune.lengths = lengths.get(tune.path);
  } catch (err) { /* without lengths, then */ }
  return tunes;
}

export function start({ make, icon, after, bar, open }) {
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
  const other = make('button', { type: 'button', textContent: 'Another folder', hidden: true, title: 'Choose another folder or .zip' });

  const api = panel({
    make, icon, after, bar, open, id: 'folder', label: 'Tunes on this computer', text: 'Folder', symbol: 'library',
    hint: 'Browse a folder of .sid files on this computer, such as an unpacked High Voltage SID Collection, or a .zip of tunes. You can also drop a folder or a .zip on the page.',
    searchLabel: 'Search the folder',
    about: ['The files are read on this computer by your browser and nothing is uploaded. The list of their names is kept in this browser, so that a reload does not lose it; "Another folder" has a way to forget it. The High Voltage SID Collection can be downloaded from ',
      make('a', { href: 'https://www.hvsc.c64.org/downloads', textContent: 'its own site', target: '_blank', rel: 'noopener' }), ' as a .7z file: unpack it and choose the folder.'],
    // Not over a folder that is being read. The list from last time, if there is one.
    async load() {
      if (taking) return;
      if (stored === undefined) stored = await kept((store) => store.get('list'));
      if (taking) return;
      if (stored) restore(); else await choose();
    },
    reading: () => '',
    read: async (tune) => new Uint8Array(await (await tune.get()).arrayBuffer()),
    failed: (tune, err) => spoken(tune.name) + ' could not be read: ' + err.message + '.',
  });
  api.head.append(other, picker, zipPicker);

  // Lists what a way to a folder finds, and shows it.
  const AGAIN = ' on the page once more: a browser does not let a page read a folder again after a reload';
  // A tune of the list kept from last time, by its path.
  async function later(path) {
    const { name, kind } = stored;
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
  function restore() {
    const { name, kind, text } = stored;
    showing = kind !== 'picked' && !source;
    other.hidden = false;
    api.list(text.split('\n').map((line) => { const [path, lengths] = line.split('\t'); return { path, lengths: lengths ? lengths.split(' ') : undefined, get: () => later(path) }; }), name);
    if (showing) api.say('This is the list kept from last time. To open a tune, ' + (kind === 'zip' ? 'choose ' + name + ' again with "Another folder".' : 'drop the folder ' + name + AGAIN + '.'));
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
      if (!tunes.length) throw new Error('there is no .sid file in it');
      taking = false; showing = false; source = null;
      other.hidden = false;
      api.say('');
      api.list(tunes, name);
      stored = { name, kind, text: tunes.map((tune) => tune.path + (tune.lengths ? '\t' + tune.lengths.join(' ') : '')).join('\n') };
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
    if (!inside.some((entry) => /\.sid$/i.test(entry.path)) && inner.length === 1) {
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
      await kept((store) => { store.delete('list'); return store.delete('folder'); });
      stored = null; source = null;
      choose();
    }));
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
    dropped(transfer) {
      const entry = transfer.items?.[0]?.webkitGetAsEntry?.();
      if (entry?.isDirectory) {
        // The folder of the list kept from last time: its files can be read again, with no new
        // listing. Whether there is such a list may still have to be looked up.
        (async () => {
          if (stored === undefined) stored = await kept((store) => store.get('list'));
          if (!fresh && !taking && stored && stored.kind === 'dropped' && entry.name === stored.name) {
            source = entry;
            restore();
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
