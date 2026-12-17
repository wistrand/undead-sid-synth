// Waiting for approval from the HVSC team: never show this to everyone before they agree.
//
// The lab's browser for the High Voltage SID Collection, loaded by lab.js only when the
// page's address asks for it. The visitor's browser reads the list and each tune from
// HVSC's own server: never host, bundle or proxy a tune or the list here.
const SITE = 'https://hvsc.de/';
const FILES = SITE + 'download/C64Music';
const LIST = '/DOCUMENTS/Songlengths.md5';
const STORE = 'undead-sid.hvsc';
const KEEP = 30 * 24 * 3600 * 1000;   // how long the list is kept, in ms: it is 5 MB, and their server's
const SHOWN = 300;                    // rows drawn at a time

const spoken = (name) => name.replace(/\.sid$/i, '').replaceAll('_', ' ');

// Text as the search compares it, of a path and of what is typed alike: only letters,
// digits and the slashes, and letters that stand alone in a row as one word, so that
// L_O_C_O, "l.o.c.o" and loco are the same.
const plain = (text) => text.toLowerCase().replace(/\.sid$/, '').replace(/['’]/g, '').replace(/[^a-z0-9/]+/g, ' ')
  .replace(/(?<![a-z0-9])[a-z](?: [a-z](?![a-z0-9]))+/g, (letters) => letters.replaceAll(' ', ''));

async function get(path, ms) {
  const answer = await fetch(FILES + path.split('/').map(encodeURIComponent).join('/'), { signal: AbortSignal.timeout(ms) });
  if (!answer.ok) throw Object.assign(new Error('the server answered ' + answer.status), { status: answer.status });
  return answer;
}

// The list as kept: a line per tune, its path and its songs' lengths.
function shorten(text) {
  const lines = [];
  let path = '';
  for (const line of text.split(/\r?\n/)) {
    if (line.startsWith('; /')) path = line.slice(2);
    else if (path && /^[0-9a-f]{32}=/i.test(line)) { lines.push(path + '\t' + line.slice(33)); path = ''; }
  }
  return lines.join('\n');
}

// The browser's cache storage, or null where there is none (a private window may refuse).
const store = async () => { try { return await caches.open(STORE); } catch (err) { return null; } };
async function drop() { try { await caches.delete(STORE); } catch (err) { /* nothing kept */ } }

async function readList() {
  const kept = await store();
  const old = await kept?.match(FILES + LIST);
  if (old && Date.now() - Number(old.headers.get('x-kept')) < KEEP) return old.text();
  try {
    const text = shorten(await (await get(LIST, 120000)).text());
    if (!text) throw new Error('the list is not in the form expected');
    // Without room for it the list is fetched again next time.
    await kept?.put(FILES + LIST, new Response(text, { headers: { 'x-kept': String(Date.now()) } })).catch(() => {});
    return text;
  } catch (err) {
    if (old) return old.text();
    throw err;
  }
}

// Folders by path, '' the top: { folders: names, files: indexes into tunes }.
function arrange(text) {
  const tunes = [], tree = new Map([['', { folders: [], files: [] }]]);
  const folder = (path) => {
    let found = tree.get(path);
    if (!found) {
      tree.set(path, found = { folders: [], files: [] });
      const cut = path.lastIndexOf('/');
      folder(path.slice(0, cut)).folders.push(path.slice(cut + 1));
    }
    return found;
  };
  for (const line of text.split('\n')) {
    const [path, lengths] = line.split('\t');
    const cut = path.lastIndexOf('/');
    folder(path.slice(0, cut)).files.push(tunes.length);
    tunes.push({ path, folder: path.slice(0, cut), name: path.slice(cut + 1), lengths: (lengths || '').trim().split(/\s+/), words: plain(path) });
  }
  for (const { folders } of tree.values()) folders.sort((a, b) => a.localeCompare(b, 'en', { sensitivity: 'base' }));
  return { tunes, tree };
}

export function start({ make, icon, after, bar, open }) {
  let list = null, loading = false, at = '', current = '', picks = 0;

  const button = make('button', { type: 'button', title: 'Tunes from the High Voltage SID Collection, read from its own server' }, icon('library'), 'Browse HVSC');
  button.setAttribute('aria-expanded', 'false');
  button.setAttribute('aria-controls', 'hvsc');
  const search = make('input', { type: 'search', placeholder: 'Search titles, folders and composers', disabled: true });
  search.setAttribute('aria-label', 'Search HVSC');
  const trail = make('div', { className: 'trail' });
  const rows = make('div', { className: 'rows' });
  const note = make('p', { className: 'fine muted' });
  note.setAttribute('role', 'status');
  const panel = make('section', { id: 'hvsc', className: 'card', hidden: true },
    make('div', { className: 'bar small' }, search, trail), rows, note,
    make('p', { className: 'fine muted' },
      'The tunes come from the ', make('a', { href: SITE, textContent: 'High Voltage SID Collection', target: '_blank', rel: 'noopener' }),
      ' and belong to their composers or other rights holders. Your browser fetches the list and each tune you pick from hvsc.de, so that server sees which tunes you open. The list is 5 MB and is kept in this browser for 30 days.'));
  panel.setAttribute('aria-label', 'High Voltage SID Collection');
  after.after(button);
  bar.append(panel);

  const row = (className, name, detail, act) => {
    const node = make('button', { type: 'button', className }, icon(className === 'folder' ? 'open' : 'tune'), make('span', { textContent: name }), make('span', { className: 'muted', textContent: detail }));
    node.addEventListener('click', act);
    return node;
  };
  const go = (path) => { at = path; search.value = ''; draw(); };

  function tuneRow(tune, withFolder) {
    const { lengths } = tune;
    const time = lengths[0].replace(/\..*/, '') + (lengths.length > 1 ? ', ' + lengths.length + ' songs' : '');
    const node = row('tune-row', spoken(tune.name), (withFolder ? spoken(tune.folder.slice(1)).replaceAll('/', ' / ') + ' · ' : '') + time, () => pick(tune, node));
    node.title = tune.path;
    if (tune.path === current) node.setAttribute('aria-current', 'true');
    return node;
  }

  // Every word somewhere in the path. First the tunes with all of them as whole words in
  // the title, then those with all of them in the title.
  function find(words) {
    const found = [[], [], []];
    for (const tune of list.tunes) {
      if (!words.every((word) => tune.words.includes(word))) continue;
      const title = ' ' + tune.words.slice(tune.words.lastIndexOf('/') + 1) + ' ';
      found[words.every((word) => title.includes(' ' + word + ' ')) ? 0 : words.every((word) => title.includes(word)) ? 1 : 2].push(tune);
    }
    return found.flat();
  }

  function draw() {
    const words = plain(search.value).split(' ').filter(Boolean);
    const names = at.split('/').slice(1);
    trail.replaceChildren(...['HVSC', ...names].flatMap((name, index) => {
      const step = make('button', { type: 'button', textContent: spoken(name) });
      step.addEventListener('click', () => go(names.slice(0, index).map((part) => '/' + part).join('')));
      return index ? [' / ', step] : [step];
    }));
    const here = list.tree.get(at);
    const files = words.length ? find(words) : here.files.map((index) => list.tunes[index]);
    const folders = words.length ? [] : here.folders;
    const fill = (from) => {
      const more = files.length - from - SHOWN;
      rows.append(...files.slice(from, from + SHOWN).map((tune) => tuneRow(tune, words.length > 0)));
      if (more > 0) {
        const on = row('more', 'Show more', more + ' left', () => { on.remove(); fill(from + SHOWN); });
        rows.append(on);
      }
    };
    rows.replaceChildren(...folders.map((name) => row('folder', spoken(name) + ' /', '', () => go(at + '/' + name))));
    fill(0);
    rows.scrollTop = 0;
    note.textContent = words.length ? (files.length ? files.length + (files.length === 1 ? ' tune' : ' tunes') + ' found in the whole collection.' : 'Nothing found. The search looks at file and folder names.') : '';
  }

  async function pick(tune, node) {
    const mine = ++picks;
    note.textContent = 'Fetching ' + spoken(tune.name) + '.';
    try {
      const bytes = new Uint8Array(await (await get(tune.path, 30000)).arrayBuffer());
      if (mine !== picks) return;
      current = tune.path;
      for (const node of rows.children) node.removeAttribute('aria-current');
      if (node.isConnected) node.setAttribute('aria-current', 'true');
      note.textContent = '';
      show(false);
      open(bytes, tune.name);
    } catch (err) {
      if (mine !== picks) return;
      // A tune that has moved since the list was read: read the list again next time.
      if (err.status === 404) drop();
      note.textContent = spoken(tune.name) + ' could not be fetched from HVSC: ' + err.message + '.';
    }
  }

  async function load() {
    if (list || loading) return;
    loading = true;
    note.textContent = 'Fetching the list of tunes from HVSC.';
    try {
      list = arrange(await readList());
      search.disabled = false;
      draw();
      search.focus();
    } catch (err) {
      note.textContent = 'The list could not be fetched from HVSC: ' + err.message + '. Close and open this panel to try again.';
    }
    loading = false;
  }

  // The panel lies over the page, so it goes away when it is done with. It opens again
  // where it was.
  function show(on) {
    panel.hidden = !on;
    button.setAttribute('aria-expanded', String(on));
    if (on) { if (list) search.focus(); else load(); }
  }
  search.addEventListener('input', draw);
  button.addEventListener('click', () => show(panel.hidden));
  document.addEventListener('pointerdown', (event) => {
    if (!panel.hidden && !panel.contains(event.target) && !button.contains(event.target)) show(false);
  });
  document.addEventListener('keydown', (event) => {
    if (event.key !== 'Escape' || panel.hidden) return;
    show(false);
    button.focus();
  });
}
