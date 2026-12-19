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

// The panel itself is shared with the folder browser.
const { panel, spoken } = await import('./lab-browse.js' + new URL(import.meta.url).search);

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

export function start({ make, icon, after, bar, open }) {
  panel({
    make, icon, after, bar, open, id: 'hvsc', label: 'High Voltage SID Collection', text: 'Browse HVSC', symbol: 'library',
    hint: 'Tunes from the High Voltage SID Collection, read from its own server', searchLabel: 'Search HVSC',
    about: ['The tunes come from the ', make('a', { href: SITE, textContent: 'High Voltage SID Collection', target: '_blank', rel: 'noopener' }),
      ' and belong to their composers or other rights holders. Your browser fetches the list and each tune you pick from hvsc.de, so that server sees which tunes you open. The list is 5 MB and is kept in this browser for 30 days.'],
    async load(api) {
      api.say('Fetching the list of tunes from HVSC.');
      try {
        const text = await readList();
        api.list(text.split('\n').map((line) => { const [path, lengths] = line.split('\t'); return { path, lengths: (lengths || '').trim().split(/\s+/).filter(Boolean) }; }), 'HVSC');
      } catch (err) {
        api.say('The list could not be fetched from HVSC: ' + err.message + '. Close and open this panel to try again.');
      }
    },
    reading: (tune) => 'Fetching ' + spoken(tune.name) + '.',
    read: async (tune) => new Uint8Array(await (await get(tune.path, 30000)).arrayBuffer()),
    failed(tune, err) {
      // A tune that has moved since the list was read: read the list again next time.
      if (err.status === 404) drop();
      return spoken(tune.name) + ' could not be fetched from HVSC: ' + err.message + '.';
    },
  });
}
