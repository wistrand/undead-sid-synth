// A panel that browses a collection of tunes by folder and by search. Where the tunes come
// from is the caller's: lab-folder.js reads a folder or a .zip on the visitor's computer.
const SHOWN = 300;                    // rows drawn at a time

const plural = (count) => count + (count === 1 ? ' tune' : ' tunes');
export const spoken = (name) => name.replace(/\.(sid|mus)$/i, '').replaceAll('_', ' ');

// Text as the search compares it, of a path and of what is typed alike: only letters,
// digits and the slashes, and letters that stand alone in a row as one word, so that
// L_O_C_O, "l.o.c.o" and loco are the same.
// How many letters wrong, missing, extra or swapped turn one word into the other, counted up
// to most + 1 (then it is far).
function slips(a, b, most) {
  let before = null, row = Array.from({ length: b.length + 1 }, (_, j) => j);
  for (let i = 1; i <= a.length; i++) {
    const next = [i];
    let least = i;
    for (let j = 1; j <= b.length; j++) {
      let cost = Math.min(row[j] + 1, next[j - 1] + 1, row[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
      if (before && i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) cost = Math.min(cost, before[j - 2] + 1);
      next.push(cost);
      least = Math.min(least, cost);
    }
    if (least > most) return most + 1;
    before = row; row = next;
  }
  return row[b.length];
}
// A search finding fewer than this looks for words with slips too.
const FUZZY_BELOW = 30;

const plain = (text) => text.toLowerCase().replace(/\.(sid|mus)$/, '').replace(/['’]/g, '').replace(/[^a-z0-9/]+/g, ' ')
  .replace(/(?<![a-z0-9])[a-z](?: [a-z](?![a-z0-9]))+/g, (letters) => letters.replaceAll(' ', ''));

// Folders by path, '' the top: { folders: names, files: indexes into tunes }. An entry is
// { path, lengths, kept } and whatever else its reader needs; a path starts with a slash.
// kept: when the tune was last opened, for a tune the browser keeps, else 0.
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
  let keptOnly = false;   // the tunes kept in this browser, in place of a folder
  let choosing = null;    // the ways to another list shown in place of the list, which the search still searches

  const button = make('button', { type: 'button', title: hint }, icon(symbol), text);
  button.setAttribute('aria-expanded', 'false');
  button.setAttribute('aria-controls', id);
  const search = make('input', { type: 'search', placeholder: 'Search titles, composers and years', disabled: true, hidden: true });
  search.setAttribute('aria-label', searchLabel);
  const trail = make('div', { className: 'trail' });
  const keptCount = make('span');
  const keptView = make('button', { type: 'button', className: 'kept-view', hidden: true, title: 'The tunes kept in this browser, which open without the folder' }, icon('kept'), keptCount);
  keptView.setAttribute('aria-pressed', 'false');
  const close = make('button', { type: 'button', className: 'only closeBtn', title: 'Close. Key: Escape' }, icon('close'));
  close.setAttribute('aria-label', 'Close');
  close.addEventListener('click', () => { show(false); button.focus(); });
  const head = make('div', { className: 'bar small' }, search, keptView, trail, close);
  const rows = make('div', { className: 'rows' });
  const note = make('p', { className: 'fine muted' });
  note.setAttribute('role', 'status');
  const progress = make('p', { className: 'fine muted', hidden: true });
  const box = make('section', { id, className: 'card browse', hidden: true }, head, rows, note, progress, make('p', { className: 'fine muted' }, ...about));
  box.setAttribute('aria-label', label);
  after.after(button);
  bar.append(box);

  const row = (className, symbol, name, detail, act) => {
    const node = make('button', { type: 'button', className, title: detail ? name + ' · ' + detail : name }, icon(symbol), make('span', { textContent: name }), make('span', { className: 'muted', textContent: detail }));
    node.addEventListener('click', act);
    return node;
  };
  const go = (path) => { at = path; keptOnly = false; choosing = null; search.value = ''; draw(); };

  function tuneRow(tune, withFolder) {
    const { lengths } = tune;
    const time = lengths[0] ? lengths[0].replace(/\..*/, '') + (lengths.length > 1 ? ', ' + lengths.length + ' songs' : '') : '';
    const year = tune.released?.match(/^[0-9?]{4}(-[0-9?]{2,4})?/)?.[0] || '';
    const where = withFolder ? spoken(tune.folder.slice(1)).replaceAll('/', ' / ') : '';
    const node = row(tune.kept ? 'tune-row kept' : 'tune-row', tune.kept ? 'kept' : 'tune', spoken(tune.name), [tune.kept ? 'kept' : '', where, year, time].filter(Boolean).join(' · '), () => pick(tune, node));
    node.title = [tune.path, tune.title && tune.title + (tune.author ? ', ' + tune.author : ''), tune.released].filter(Boolean).join('\n');
    if (tune.path === current) node.setAttribute('aria-current', 'true');
    return node;
  }

  // Every word somewhere in the path or the tune's details (title, author, release). First the
  // tunes with all of them as whole words in the title, then those with all of them in the title.
  const has = (tune, words) => words.every((word) => tune.words.includes(word) || tune.more?.includes(word));
  function find(words) {
    const found = [[], [], []];
    for (const tune of list.tunes.concat(list.away)) {
      if (!has(tune, words)) continue;
      const title = ' ' + tune.words.slice(tune.words.lastIndexOf('/') + 1) + ' ';
      found[words.every((word) => title.includes(' ' + word + ' ')) ? 0 : words.every((word) => title.includes(word)) ? 1 : 2].push(tune);
    }
    // Few found: those that match with a slip, a letter wrong, missing, extra or two swapped
    // in a word of four letters or more (two in one of eight or more), after them.
    if (found[0].length + found[1].length + found[2].length < FUZZY_BELOW && words.some((word) => word.length >= 4)) {
      const exact = new Set(found.flat());
      for (const tune of list.tunes.concat(list.away)) if (!exact.has(tune) && near(tune, words)) found.push([tune]);
    }
    // Kept tunes first, in that order otherwise.
    return found.flat().sort((a, b) => Boolean(b.kept) - Boolean(a.kept));
  }
  // Every word in the text as it is, or a word there (or its start) within its slips.
  const near = (tune, words) => {
    tune.tokens ??= (tune.words + ' ' + (tune.more || '')).split(/[ /]+/).filter(Boolean);
    return words.every((word) => {
      if (tune.words.includes(word) || tune.more?.includes(word)) return true;
      if (word.length < 4) return false;
      const most = word.length >= 8 ? 2 : 1;
      return tune.tokens.some((token) => Math.abs(token.length - word.length) <= most ? slips(word, token, most) <= most : token.length > word.length && slips(word, token.slice(0, word.length), most) <= most);
    });
  };

  // The kept tunes, the one opened last first, and how many of them each folder holds.
  function keptTunes() {
    const tunes = list.tunes.filter((tune) => tune.kept).concat(list.away).sort((a, b) => b.kept - a.kept), within = new Map();
    for (const tune of tunes) if (!tune.away) for (let path = tune.folder; path; path = path.slice(0, path.lastIndexOf('/'))) within.set(path, (within.get(path) || 0) + 1);
    keptView.hidden = !tunes.length;
    if (!tunes.length) keptOnly = false;
    keptCount.textContent = 'Kept ' + tunes.length;
    keptView.setAttribute('aria-pressed', String(keptOnly));
    return { tunes, within };
  }

  function draw() {
    const words = plain(search.value).split(' ').filter(Boolean);
    const showingChoices = Boolean(choosing && !words.length);
    rows.classList.toggle('choices', showingChoices);
    if (showingChoices) { trail.replaceChildren(); rows.replaceChildren(...choosing); note.textContent = ''; return; }
    const names = keptOnly ? [] : at.split('/').slice(1);
    const kept = keptTunes();
    trail.replaceChildren(...[top, ...names].flatMap((name, index) => {
      const step = make('button', { type: 'button', textContent: spoken(name) });
      step.addEventListener('click', () => go(names.slice(0, index).map((part) => '/' + part).join('')));
      return index ? [' / ', step] : [step];
    }), ...(keptOnly ? [' / Kept'] : []));
    const here = list.tree.get(at);
    const files = keptOnly ? (words.length ? kept.tunes.filter((tune) => has(tune, words)) : kept.tunes)
      : words.length ? find(words) : here.files.map((index) => list.tunes[index]);
    const folders = words.length || keptOnly ? [] : here.folders;
    const fill = (from) => {
      const more = files.length - from - SHOWN;
      rows.append(...files.slice(from, from + SHOWN).map((tune) => tuneRow(tune, words.length > 0 || keptOnly)));
      if (more > 0) {
        const on = row('more', 'tune', 'Show more', more + ' left', () => { on.remove(); fill(from + SHOWN); });
        rows.append(on);
      }
    };
    rows.replaceChildren(...folders.map((name) => {
      const count = kept.within.get(at + '/' + name);
      return row(count ? 'folder kept' : 'folder', 'open', spoken(name) + ' /', count ? count + ' kept' : '', () => go(at + '/' + name));
    }));
    fill(0);
    rows.scrollTop = 0;
    note.textContent = keptOnly ? (words.length ? files.length + ' of the kept tunes found.' : plural(files.length) + ' kept in this browser, the one opened last first. ' + (files.length === 1 ? 'It opens' : 'They open') + ' without the folder.') : words.length ? (files.length ? files.length + (files.length === 1 ? ' tune' : ' tunes') + ' found in the whole collection.' : 'Nothing found, not even with a letter or two different. The search looks at file and folder names.') : '';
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
      // A tune opened is kept: the reader set when.
      if (tune.kept && !node.classList.contains('kept')) {
        node.classList.add('kept');
        node.firstChild.replaceWith(icon('kept'));
        node.lastChild.textContent = ['kept', node.lastChild.textContent].filter(Boolean).join(' · ');
      }
      keptTunes();
      note.textContent = '';
      show(false);
      open(bytes, tune.name, undefined, null, true, tune.lengths?.length ? tune.lengths : null);
    } catch (err) {
      if (mine !== picks) return;
      note.textContent = failed(tune, err);
    }
  }

  const api = {
    head,
    say(words) { note.textContent = words; },
    // Ways to a list, in place of one. The list there was is still searched; with no ways,
    // while a list is read, nothing is.
    choices(...nodes) {
      choosing = nodes; keptOnly = false;
      search.hidden = !list;
      search.disabled = !list || !nodes.length; search.value = '';
      trail.replaceChildren();
      rows.classList.toggle('choices', nodes.length > 0);
      rows.replaceChildren(...nodes);
    },
    // No list at all.
    reset() { list = null; choosing = null; search.hidden = true; search.disabled = true; search.value = ''; },
    // keptFirst: start in the kept tunes, if there are any. away: kept tunes not in the list,
    // shown with the kept ones only.
    list(entries, name, keptFirst = false, away = []) {
      list = arrange(entries);
      list.away = away.map((entry) => {
        const cut = entry.path.lastIndexOf('/');
        return { ...entry, away: true, folder: entry.path.slice(0, cut), name: entry.path.slice(cut + 1), lengths: entry.lengths || [], words: plain(entry.path) };
      });
      // In the list first: a kept tune away is one only if the list has no tune of that path.
      list.byPath = new Map([...list.away, ...list.tunes].map((tune) => [tune.path, tune]));
      top = name; at = ''; current = ''; choosing = null;
      keptOnly = keptFirst && (list.away.length > 0 || list.tunes.some((tune) => tune.kept));
      // A collection in one folder of its own opens in it.
      for (let here = list.tree.get(at); !here.files.length && here.folders.length === 1; here = list.tree.get(at)) at += '/' + here.folders[0];
      search.hidden = false;
      search.disabled = false;
      draw();
      if (!box.hidden) search.focus();
    },
    show(on) { show(on); },
    // A tune kept just now, from outside the list: one of the kept ones, or marked if the list has it.
    kept(entry) {
      if (!list) return;
      const there = list.byPath.get(entry.path);
      if (there) { there.kept = entry.kept; there.hash = entry.hash; }
      else {
        const cut = entry.path.lastIndexOf('/');
        const tune = { ...entry, away: true, folder: entry.path.slice(0, cut), name: entry.path.slice(cut + 1), lengths: [], words: plain(entry.path) };
        list.away.push(tune);
        list.byPath.set(tune.path, tune);
        api.details([[tune.path, entry.about]]);
      }
      if (!box.hidden) draw(); else keptTunes();
    },
    // A line on reading in the background; none when it is done.
    progress(words) { progress.textContent = words; progress.hidden = !words; },
    // Tunes' details, [path, [title, author, released]] each; 'last' when no more are coming,
    // so that a search shown is made again with all of them.
    details(pairs, last = false) {
      if (!list) return;
      for (const [path, [title, author, released]] of pairs) {
        const tune = list.byPath.get(path);
        if (!tune) continue;
        Object.assign(tune, { title, author, released, more: plain([title, author, released].join(' ')) });
      }
      if (last && search.value.trim() && !box.hidden) draw();
    },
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
  keptView.addEventListener('click', () => { keptOnly = !keptOnly; choosing = null; draw(); });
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
