#!/usr/bin/env node
// UndeadSID's tools for an AI assistant (the Model Context Protocol), run by Node:
//   node undead-sid-mcp.mjs [FOLDER]
// Without a folder the files go to one of the server's own, in the machine's place for
// temporary files, a new one for each run.
// The server is undead_sid_mcp.wasm beside this file (crates/sid-mcp, built by
// scripts/build-mcp.sh). This file is all it has of the machine: stdin, stdout and the
// one folder, where the files it renders go. One JSON-RPC message a line; nothing else
// is written to stdout.
import { readFileSync, writeFileSync, readdirSync, statSync, lstatSync, mkdirSync, realpathSync } from 'node:fs';
import { tmpdir, userInfo, homedir } from 'node:os';
import { createInterface } from 'node:readline';
import { join, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

// The folder as it was asked for. A program that starts this one may hand over a
// placeholder it was to fill in: Claude Desktop on Linux gave "${DOCUMENTS}/UndeadSID" as
// written (2026-12-29). The user's own folders are filled in here; a folder that was
// left out may arrive as an empty word or as another placeholder, and both mean none.
const place = (name) => {
  if (name === 'HOME') return homedir();
  const usual = { DOCUMENTS: 'Documents', DESKTOP: 'Desktop', DOWNLOADS: 'Downloads' }[name];
  if (!usual) return undefined;
  // Where the desktop says the folder is (it may have another name in the user's
  // language), else its usual name in the home folder.
  try {
    const key = { DOCUMENTS: 'XDG_DOCUMENTS_DIR', DESKTOP: 'XDG_DESKTOP_DIR', DOWNLOADS: 'XDG_DOWNLOAD_DIR' }[name];
    const said = new RegExp('^' + key + '="(.*)"$', 'm').exec(readFileSync(join(process.env.XDG_CONFIG_HOME || join(homedir(), '.config'), 'user-dirs.dirs'), 'utf8'));
    if (said) return said[1].replace(/^\$HOME/, homedir());
  } catch { /* no such file: not that kind of desktop */ }
  return join(homedir(), usual);
};
let asked = (process.argv[2] ?? '').replace(/\$\{(HOME|DOCUMENTS|DESKTOP|DOWNLOADS)\}/g, (_, name) => place(name)).replace(/\$\{(\/|pathSeparator)\}/g, sep);
if (!asked || asked.includes('${')) asked = undefined;
let folder, earlier = [];
try {
  if (asked) {
    // Made if it is not there: the folder a user picked when installing may not be yet.
    mkdirSync(asked, { recursive: true });
    if (!statSync(asked).isDirectory()) throw new Error();
    folder = realpathSync(asked);
  } else {
    // The server's own: one for this user, made if it is not there and open to them alone.
    let user = '';
    try { user = userInfo().username.replace(/[^A-Za-z0-9._-]/g, ''); } catch { /* no name: one folder */ }
    const own = join(tmpdir(), user ? 'undead-sid-mcp-' + user : 'undead-sid-mcp');
    try { mkdirSync(own, { mode: 0o700 }); } catch { /* there from an earlier run */ }
    // A folder itself, not a link someone put in its place.
    if (!lstatSync(own).isDirectory()) throw new Error();
    // A folder for this run inside it, so that one session's files are together and
    // apart from every other's: the day and time it began (UTC), and the process.
    const now = new Date().toISOString();
    const session = join(own, now.slice(0, 10).replace(/-/g, '') + '-' + now.slice(11, 19).replace(/:/g, '') + '-' + process.pid);
    mkdirSync(session, { mode: 0o700 });
    folder = realpathSync(session);
    // The runs before this one, newest first: their files are read by name as this
    // run's are.
    earlier = readdirSync(own, { withFileTypes: true }).filter((entry) => entry.isDirectory()).map((entry) => join(realpathSync(own), entry.name)).filter((other) => other !== folder).sort().reverse();
  }
} catch {
  console.error(asked ? 'undead-sid-mcp: FOLDER needs to be a folder, or a place where one can be made; leave it out and the files go to a folder of the server\'s own' : 'undead-sid-mcp: no folder could be made in ' + tmpdir() + ' for the files it renders');
  process.exit(2);
}

// A name the server made or a model gave: a file of the folder, never a path.
const plain = (name) => /^[A-Za-z0-9][A-Za-z0-9._ -]*$/.test(name) && name.length <= 128;
let x;
const bytes = (at, length) => new Uint8Array(x.memory.buffer, at, length);
const named = (at, length) => new TextDecoder().decode(bytes(at, length));
// Into the server's input: the call may grow the memory, so its place is asked first.
const put = (data) => {
  const at = x.mcp_input(data.length);
  if (!at) return -1;
  bytes(at, data.length).set(data);
  return data.length;
};
const filesOf = (where) => readdirSync(where, { withFileTypes: true }).filter((entry) => entry.isFile() && plain(entry.name)).map((entry) => entry.name);
// Where a file of that name is: this run's folder, or an earlier run's that has it.
const find = (file) => [folder, ...earlier].map((where) => join(where, file)).find((path) => { try { return statSync(path).isFile(); } catch { return false; } });
const host = {
  write(name, nameLength, data, length) {
    try {
      const file = named(name, nameLength);
      if (!plain(file)) return 1;
      writeFileSync(join(folder, file), bytes(data, length));
      return 0;
    } catch { return 1; }
  },
  read(name, nameLength) {
    try {
      const file = named(name, nameLength);
      const path = plain(file) && find(file);
      return path ? put(readFileSync(path)) : -1;
    } catch { return -1; }
  },
  list() {
    try {
      const lines = [];
      for (const where of [...earlier].reverse().concat(folder)) {
        const run = earlier.length ? where.slice(where.lastIndexOf(sep) + 1) : '';
        for (const name of filesOf(where)) lines.push(run + '\t' + name + '\t' + statSync(join(where, name)).size);
      }
      return put(new TextEncoder().encode(lines.join('\n')));
    } catch { return -1; }
  },
  place(name, nameLength) {
    try {
      const file = named(name, nameLength);
      const path = plain(file) && find(file);
      return path ? put(new TextEncoder().encode(path)) : 0;
    } catch { return 0; }
  },
};

const wasm = readFileSync(fileURLToPath(new URL('undead_sid_mcp.wasm', import.meta.url)));
x = new WebAssembly.Instance(new WebAssembly.Module(wasm), { host }).exports;
// Counted on from what the folder holds, so that a new run never writes over a file of
// an earlier one.
const count = [folder, ...earlier].flatMap(filesOf).reduce((most, name) => Math.max(most, Number(/^undead-sid-(\d+)\./.exec(name)?.[1] ?? 0)), 0);
x.mcp_start(put(new TextEncoder().encode(folder + sep)), count);
console.error('undead-sid-mcp: serving MCP on stdin and stdout, files go to ' + folder);

const lines = createInterface({ input: process.stdin, crlfDelay: Infinity });
lines.on('line', (line) => {
  const length = put(new TextEncoder().encode(line));
  if (length < 0) return;
  if (x.mcp_line(length)) process.stdout.write(named(x.mcp_output(), x.mcp_output_length()) + '\n');
});
lines.on('close', () => process.exit(0));
