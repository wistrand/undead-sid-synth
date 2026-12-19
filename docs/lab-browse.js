// A panel that browses a collection of tunes by folder and by search. Where the tunes come
// from is the caller's: lab-folder.js reads a folder or a .zip on the visitor's computer,
// hvsc.js the High Voltage SID Collection's own server.
const SHOWN = 300;                    // rows drawn at a time

export const spoken = (name) => name.replace(/\.sid$/i, '').replaceAll('_', ' ');

// Text as the search compares it, of a path and of what is typed alike: only letters,
// digits and the slashes, and letters that stand alone in a row as one word, so that
// L_O_C_O, "l.o.c.o" and loco are the same.
const plain = (text) => text.toLowerCase().replace(/\.sid$/, '').replace(/['’]/g, '').replace(/[^a-z0-9/]+/g, ' ')
  .replace(/(?<![a-z0-9])[a-z](?: [a-z](?![a-z0-9]))+/g, (letters) => letters.replaceAll(' ', ''));

// Folders by path, '' the top: { folders: names, files: indexes into tunes }. An entry is
// { path, lengths } and whatever else its reader needs; a path starts with a slash.
function arrange(entries) {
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
  const order = new Intl.Collator('en', { sensitivity: 'base' }).compare;
  for (const entry of [...entries].sort((a, b) => order(a.path, b.path))) {
    const { path } = entry, cut = path.lastIndexOf('/');
    folder(path.slice(0, cut)).files.push(tunes.length);
    tunes.push({ ...entry, folder: path.slice(0, cut), name: path.slice(cut + 1), lengths: entry.lengths || [], words: plain(path) });
  }
  for (const { folders } of tree.values()) folders.sort(order);
  return { tunes, tree };
}

// 'load(api)' is called when the panel opens with no list: it gives one with api.list, or
// says why not with api.say, or offers ways to one with api.choices. 'read(tune)' resolves
// to the tune's bytes, 'reading(tune)' and 'failed(tune, error)' to what the panel says.
export function panel({ make, icon, after, bar, open, id, label, text, symbol, hint, searchLabel, about, load, read, reading, failed }) {
  let list = null, loading = false, top = '', at = '', current = '', picks = 0;

  const button = make('button', { type: 'button', title: hint }, icon(symbol), text);
  button.setAttribute('aria-expanded', 'false');
  button.setAttribute('aria-controls', id);
  const search = make('input', { type: 'search', placeholder: 'Search titles, folders and composers', disabled: true });
  search.setAttribute('aria-label', searchLabel);
  const trail = make('div', { className: 'trail' });
  const head = make('div', { className: 'bar small' }, search, trail);
  const rows = make('div', { className: 'rows' });
  const note = make('p', { className: 'fine muted' });
  note.setAttribute('role', 'status');
  const box = make('section', { id, className: 'card browse', hidden: true }, head, rows, note, make('p', { className: 'fine muted' }, ...about));
  box.setAttribute('aria-label', label);
  after.after(button);
  bar.append(box);

  const row = (className, name, detail, act) => {
    const node = make('button', { type: 'button', className }, icon(className === 'folder' ? 'open' : 'tune'), make('span', { textContent: name }), make('span', { className: 'muted', textContent: detail }));
    node.addEventListener('click', act);
    return node;
  };
  const go = (path) => { at = path; search.value = ''; draw(); };

  function tuneRow(tune, withFolder) {
    const { lengths } = tune;
    const time = lengths[0] ? lengths[0].replace(/\..*/, '') + (lengths.length > 1 ? ', ' + lengths.length + ' songs' : '') : '';
    const where = withFolder ? spoken(tune.folder.slice(1)).replaceAll('/', ' / ') : '';
    const node = row('tune-row', spoken(tune.name), [where, time].filter(Boolean).join(' · '), () => pick(tune, node));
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
    trail.replaceChildren(...[top, ...names].flatMap((name, index) => {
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
    note.textContent = reading(tune);
    try {
      const bytes = await read(tune);
      if (mine !== picks) return;
      current = tune.path;
      for (const node of rows.children) node.removeAttribute('aria-current');
      if (node.isConnected) node.setAttribute('aria-current', 'true');
      note.textContent = '';
      show(false);
      open(bytes, tune.name);
    } catch (err) {
      if (mine !== picks) return;
      note.textContent = failed(tune, err);
    }
  }

  const api = {
    head,
    say(words) { note.textContent = words; },
    // Ways to a list, in place of one.
    choices(...nodes) {
      list = null; search.disabled = true; search.value = '';
      trail.replaceChildren();
      rows.replaceChildren(...nodes);
    },
    list(entries, name) {
      list = arrange(entries);
      top = name; at = ''; current = '';
      // A collection in one folder of its own opens in it.
      for (let here = list.tree.get(at); !here.files.length && here.folders.length === 1; here = list.tree.get(at)) at += '/' + here.folders[0];
      search.disabled = false;
      draw();
      if (!box.hidden) search.focus();
    },
    show(on) { show(on); },
  };

  async function start() {
    if (list || loading) return;
    loading = true;
    try { await load(api); } finally { loading = false; }
  }

  // The panel lies over the page, so it goes away when it is done with. It opens again
  // where it was.
  function show(on) {
    box.hidden = !on;
    button.setAttribute('aria-expanded', String(on));
    if (on) { if (list) search.focus(); else start(); }
  }
  search.addEventListener('input', draw);
  button.addEventListener('click', () => show(box.hidden));
  document.addEventListener('pointerdown', (event) => {
    if (!box.hidden && !box.contains(event.target) && !button.contains(event.target)) show(false);
  });
  document.addEventListener('keydown', (event) => {
    if (event.key !== 'Escape' || box.hidden) return;
    show(false);
    button.focus();
  });
  return api;
}
