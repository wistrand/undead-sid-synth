# UndeadSID's tools for an AI assistant (MCP)

An early version: the tools and the song file's format may still change.

An MCP server that plays the Commodore 64's SID chip: an assistant designs sounds,
writes songs and renders them as WAV and `.sid` files, keeps each as one `.sidsong`
file, writes it as a REAPER project or an Ableton Live set, and explains the chip with
pictures. It is two files, `undead-sid-mcp.mjs` and `undead_sid_mcp.wasm`, and needs
Node and nothing else. It runs on your computer and does not use the network.

It comes as two downloads from the project's page (`docs/mcp.html`), the same for Linux, macOS and Windows: `UndeadSID.mcpb`, a
bundle for Claude Desktop, and `UndeadSID-MCP.zip`, the two files in one folder for
every other client. `scripts/build-mcp.sh` builds both from the source.

## Install in Claude Desktop with the bundle

1. Open `UndeadSID.mcpb` with Claude Desktop (double-click it, or Settings, Extensions,
   and choose the file).
2. In the dialog, pick the folder for the files, or leave it empty.
3. Start a new chat and ask for a SID song.

Claude Desktop brings its own Node; nothing else needs installing.

## Install by hand

You need Node 18 or later (`node --version`; tested with Node 26 on Linux only) and the
two files in one folder, anywhere: `UndeadSID-MCP.zip` unpacked is that folder. Below,
`/PATH/TO` is that folder, written out in full.

The command every client runs is:

```
node /PATH/TO/undead-sid-mcp.mjs [FOLDER]
```

### Claude Code

```
claude mcp add undead-sid -- node /PATH/TO/undead-sid-mcp.mjs
```

With a folder of your choice for the files:

```
claude mcp add undead-sid -- node /PATH/TO/undead-sid-mcp.mjs /home/you/Music/UndeadSID
```

Add `--scope user` after `add` to have it in every project. `claude mcp list` shows
whether it connected; `claude mcp remove undead-sid` removes it.

### Claude Desktop, without the bundle

Settings, Developer, Edit Config opens `claude_desktop_config.json`:

| System  | Where the file is                                                 |
|---------|-------------------------------------------------------------------|
| macOS   | `~/Library/Application Support/Claude/claude_desktop_config.json` |
| Windows | `%APPDATA%\Claude\claude_desktop_config.json`                     |
| Linux   | `~/.config/Claude/claude_desktop_config.json`                     |

Add the server under `mcpServers`, beside any that are there, and restart Claude Desktop:

```json
{
  "mcpServers": {
    "undead-sid": {
      "command": "node",
      "args": ["/PATH/TO/undead-sid-mcp.mjs"]
    }
  }
}
```

For a folder of your choice, add it as a second item in `args`. On Windows write a path
with doubled backslashes: `"C:\\Users\\you\\undead-sid\\undead-sid-mcp.mjs"`. If `node` is
not found, give its full path as `command` (`which node`, or `where node` on Windows).

### Any other MCP client

Configure a local (stdio) server with the command above. The server speaks one JSON-RPC
message per line on stdin and stdout and writes one line to stderr when it starts.

## Where the files go

- **With a FOLDER**: into that folder, created if it does not exist. New files increment
  from the highest number already there, so nothing is overwritten.
- **Without one**: into a dedicated folder in your system's temporary directory
  (`/tmp/undead-sid-mcp-YOU/` on Linux), with a new subfolder for each run. Files from
  earlier runs can still be read by name. A restart of the computer may clear them: copy
  out what you want to keep.

The server reads and writes nowhere else, and an assistant cannot give it a path.

If the assistant asks for read access to that folder, it needs it to hand you the
whole WAV: say yes, or pick a folder you already share with it.

## Check that it runs

```
echo '{"jsonrpc":"2.0","id":1,"method":"tools/list"}' | node /PATH/TO/undead-sid-mcp.mjs
```

answers with one long line naming ten tools, and prints the active folder to stderr.

## Removing

Remove the extension in Claude Desktop's settings, or the entry you added, and delete
the two files. The rendered files stay where they are until you delete them.

## The other way to run it (Linux)

The standalone has the same server built in: `undead-sid --mcp [FOLDER]`. Same tools,
same answers.
