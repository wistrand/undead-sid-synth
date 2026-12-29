//! UndeadSID as tools for a model, over the Model Context Protocol. One JSON-RPC
//! message a line in, one out ([Server::line]); whoever runs it owns stdin, stdout and the
//! folder ([Host]): the standalone (`undead-sid --mcp FOLDER`) and, as wasm, a Node
//! program (`undead-sid-mcp.mjs`, see the exports at the end). The plan is in
//! agent_docs/plan.md, "UndeadSID as tools for an AI assistant".
//!
//! What is here: the handshake of the revisions up to 2025-11-25 (`initialize`), `ping`,
//! `tools/list` and `tools/call`. The guide a model needs is served by a tool
//! (`read_guide`), since a skill beside the server would not be where the server is.
//! Not here: the 2026 revision's `server/discover` (not read yet), tune files, the bank.
//!
//! Files are written only into the host's folder, under names made here: a model cannot
//! name a path, and this crate touches no file itself. The folder is the host's own, in
//! the machine's place for temporary files unless one is given. A tool answers with
//! where a file is, never with what is in it; `read_file` gives the contents to a client
//! that cannot open the folder (user, 2026-12-29).

mod probe;
mod song;

use sid_params::params::{self, Kind};
use sid_params::patches::FACTORY;
use sid_params::player::Player;
use sid_player::json::{self, Value};

/// The folder files go to and come from, as whoever runs the server has it.
pub trait Host {
    /// Writes a file of that name into the folder. The error is why it could not.
    fn write(&mut self, name: &str, bytes: &[u8]) -> Result<(), String>;
    /// A file of the folder.
    fn read(&mut self, name: &str) -> Result<Vec<u8>, String>;
    /// A file of the folder, or of an earlier run's where the host keeps those.
    /// The file's whole path, to tell the user where it is: where it was found, or
    /// where one of that name would be written.
    fn place(&self, name: &str) -> String;
    /// The files that can be read, oldest run first: the run each is of ("" where the
    /// host has one folder), its name and its size in bytes.
    fn list(&mut self) -> Vec<(String, String, u64)>;
}

/// The number in a name this server made (`undead-sid-NNN.ext`): a server counts on from
/// the highest in its folder, so that a new run never writes over an earlier one's file.
pub fn number_of(name: &str) -> Option<u32> {
    name.strip_prefix("undead-sid-")?.split('.').next()?.parse().ok()
}

const RATE: u32 = 44_100;
const MAX_SECONDS: f64 = 60.0;
const MAX_NOTES: usize = 2000;
/// The revision answered when the client names one this was not written against.
const REVISION: &str = "2025-06-18";
const KNOWN: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

const GUIDE: &[(&str, &str, &str)] = &[
    ("start", "What the instrument is and how to work with these tools. Read first.", include_str!("mcp-guide.md")),
    ("settings", "Every setting with its range and default, from the program's own table.", ""),
    ("grains", "The instrument as grains: what the Grain settings do.", include_str!("mcp-guide-grains.md")),
    ("songs", "A whole song: the format, the sounds of a .sid file, render_song and write_sid. Read before writing a song.", include_str!("mcp-guide-songs.md")),
    // The chip's own account of itself, held to the model by a test in undead-sid.
    ("chip", "How the SID chip works, part by part: oscillators, waveforms, the envelope, the filter, the volume register, what can be read, and how the 6581 and the 8580 differ. For explaining the chip to someone. Long: name a section to read one.", sid_core::guide::CHIP),
    ("techniques", "What people do with the chip: hard restart, arpeggios, drums, pulse and filter sweeps, samples, combined waveforms. Each points back at its cause in the part chip. Long: name a section to read one.", sid_core::guide::TECHNIQUES),
];

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let word = (group[0] as u32) << 16 | (*group.get(1).unwrap_or(&0) as u32) << 8 | *group.get(2).unwrap_or(&0) as u32;
        for place in 0..4 {
            out.push(if place <= group.len() { LETTERS[(word >> (18 - 6 * place) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// A part's section: from the heading of that name (a line of #s and the name, case
/// aside) to the next heading of its level or above. With the sections there are, where
/// there is none of the name.
fn section(body: &str, name: &str) -> Result<String, String> {
    let heading = |line: &str| -> Option<(usize, String)> {
        let level = line.bytes().take_while(|byte| *byte == b'#').count();
        (level >= 2 && line[level..].starts_with(' ')).then(|| (level, line[level..].trim().to_string()))
    };
    let lines: Vec<&str> = body.lines().collect();
    let Some((from, level)) = lines.iter().enumerate().find_map(|(at, line)| heading(line).filter(|(_, title)| title.eq_ignore_ascii_case(name.trim())).map(|(level, _)| (at, level))) else {
        let all: Vec<String> = lines.iter().filter_map(|line| heading(line)).map(|(level, title)| format!("{}- {title}", "  ".repeat(level - 2))).collect();
        return Err(format!("this part has no section {name:?}. Its sections:\n{}", all.join("\n")));
    };
    let to = lines.iter().enumerate().skip(from + 1).find(|(_, line)| heading(line).is_some_and(|(other, _)| other <= level)).map_or(lines.len(), |(at, _)| at);
    Ok(lines[from..to].join("\n"))
}

fn object(members: Vec<(&str, Value)>) -> Value {
    Value::Object(members.into_iter().map(|(key, value)| (key.to_string(), value)).collect())
}

fn text(value: impl AsRef<str>) -> Value {
    Value::String(value.as_ref().to_string())
}

/// A number that may have a fraction, from JSON.
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.text().parse().ok().filter(|n: &f64| n.is_finite()),
        _ => None,
    }
}

/// The settings part of the guide, written from the parameter table so that it cannot
/// say another thing than the program does.
fn settings_guide() -> String {
    let mut out = String::from("# Settings\n\nGive a setting to `render` by its name as written here, or by its ID. Values are whole numbers.\n\n| ID | Name | Range | Default | Values |\n|---|---|---|---|---|\n");
    for def in (0..params::COUNT).filter_map(params::def) {
        let values = match def.kind {
            Kind::Number => def.units.to_string(),
            Kind::Toggle => "0 off, 1 on".to_string(),
            Kind::Choice(names) | Kind::Labeled(names) => names.iter().enumerate().map(|(at, name)| format!("{} {name}", def.min + at as i32)).collect::<Vec<_>>().join(", "),
        };
        out.push_str(&format!("| {} | {} | {} to {} | {} | {} |\n", def.id, def.title, def.min, def.max, def.default, values));
    }
    out
}

fn tools() -> Value {
    let no_arguments = || object(vec![("type", text("object")), ("additionalProperties", Value::Bool(false))]);
    let tool = |name: &str, description: &str, schema: Value| object(vec![("name", text(name)), ("description", text(description)), ("inputSchema", schema)]);
    let string = |description: &str| object(vec![("type", text("string")), ("description", text(description))]);
    Value::Array(vec![
        tool(
            "read_guide",
            "How to make sounds with UndeadSID, a synth that plays the Commodore 64's SID chip, and how that chip works. Call it without arguments for the list of parts, then read the part 'start' before the first call of any other tool here. To explain the chip itself to someone, read the parts 'chip' and 'techniques': they say what is measured and what this chip model does and does not do.",
            object(vec![("type", text("object")), ("properties", object(vec![("part", string("The part to read: start, settings, grains, songs, chip or techniques. Leave out for the list.")), ("section", string("One section of the part, by its heading, for a long part such as chip: \"The envelope\". Leave out for the whole part."))]))]),
        ),
        tool("list_patches", "The names of the factory patches. Read the guide first (read_guide).", no_arguments()),
        tool(
            "get_patch",
            "A factory patch as settings: every setting that differs from its default, by name. Read the guide first (read_guide).",
            object(vec![("type", text("object")), ("properties", object(vec![("name", string("The patch's name, as list_patches gives it."))])), ("required", Value::Array(vec![text("name")]))]),
        ),
        tool(
            "render",
            "Plays notes with a sound and writes them as a WAV file (one channel, 44.1 kHz) for the user to hear. Returns where the file is, its length and its level. Read the guide first (read_guide).",
            object(vec![
                ("type", text("object")),
                (
                    "properties",
                    object(vec![
                        ("patch", string("A factory patch to start from. Leave out to start from the defaults.")),
                        ("settings", object(vec![("type", text("object")), ("description", text("Settings on top of the patch: a name or ID from the guide's part 'settings', and a whole number.")), ("additionalProperties", object(vec![("type", text("integer"))]))])),
                        (
                            "notes",
                            object(vec![
                                ("type", text("array")),
                                ("description", text("The notes to play.")),
                                (
                                    "items",
                                    object(vec![
                                        ("type", text("object")),
                                        (
                                            "properties",
                                            object(vec![
                                                ("note", object(vec![("type", text("integer")), ("description", text("MIDI note number, 60 is middle C."))])),
                                                ("start", object(vec![("type", text("number")), ("description", text("Seconds from the beginning."))])),
                                                ("length", object(vec![("type", text("number")), ("description", text("Seconds the key is held."))])),
                                            ]),
                                        ),
                                        ("required", Value::Array(vec![text("note"), text("start"), text("length")])),
                                    ]),
                                ),
                            ]),
                        ),
                        ("tail", object(vec![("type", text("number")), ("description", text("Seconds kept after the last key is let go, for the release. 1 if left out."))])),
                    ]),
                ),
                ("required", Value::Array(vec![text("notes")])),
            ]),
        ),
        tool(
            "render_song",
            "Plays a whole song, several tracks with their own sounds, and writes it as a WAV file (stereo, 44.1 kHz). With it comes a picture of the notes, a piano roll (PNG). With from, seconds or only both are of a part: a stretch, or some tracks alone. Read the guide's part 'songs' first (read_guide): it describes the song object.",
            object(vec![("type", text("object")), ("properties", object(vec![("song", object(vec![("type", text("object")), ("description", text("The song, as the guide's part 'songs' describes it. It is also saved in the server's folder as a .sidsong file, and the answer gives the file's name."))])), ("file", string("In place of song: the name of a song an earlier call saved, such as \"undead-sid-004.sidsong\". A name, not a path. This is how to go on with a song: never ask for access to the server's folder to edit it.")), ("changes", object(vec![("type", text("array")), ("description", text("With file: changes to make to that song before it is used, each {\"at\": \"tracks/bass/notes\", \"to\": VALUE}; without \"to\" the thing is taken out. The song with the changes is saved under a new name, which the answer gives. See the guide's part 'songs'."))])), ("only", object(vec![("type", text("array")), ("description", text("Names of tracks to play alone, for hearing a part: [\"bass\", \"kick\"]."))])), ("from", object(vec![("type", text("number")), ("description", text("Seconds into the song where the WAV starts, for a snippet."))])), ("seconds", object(vec![("type", text("number")), ("description", text("With from: how long the snippet is."))]))]))]),
        ),
        tool(
            "write_sid",
            "Writes a song as a .sid file, the Commodore 64's music format, and checks the file by running it. For a song arranged for a chip's three voices (up to three chips); otherwise the answer says what is in the way. A song too long for the file is written as far as it fits, and the answer says so: give the user that file and the WAV, and rework the song only if they ask for all of it as a .sid file. Read the guide's part 'songs' first (read_guide).",
            object(vec![("type", text("object")), ("properties", object(vec![("song", object(vec![("type", text("object")), ("description", text("The song, as the guide's part 'songs' describes it. It is also saved in the server's folder as a .sidsong file, and the answer gives the file's name."))])), ("file", string("In place of song: the name of a song an earlier call saved, such as \"undead-sid-004.sidsong\". A name, not a path. This is how to go on with a song: never ask for access to the server's folder to edit it.")), ("changes", object(vec![("type", text("array")), ("description", text("With file: changes to make to that song before it is used, each {\"at\": \"tracks/bass/notes\", \"to\": VALUE}; without \"to\" the thing is taken out. The song with the changes is saved under a new name, which the answer gives. See the guide's part 'songs'."))]))]))]),
        ),
        tool(
            "play_registers",
            "Plays register writes on the bare SID chip, to show how the chip behaves: answers with the sound as a WAV, what the envelopes and voices did to the cycle, and a picture of it. Give the name of an example from the guide's parts 'chip' and 'techniques' (read_guide), or writes of your own, or a stretch of a song (file or song, with at) to show what its voices really do there: a drum, a slide, an arpeggio. For explaining and checking, not for hearing music: use render and render_song for that.",
            object(vec![("type", text("object")), ("properties", object(vec![
                ("example", string("The name of an example in the guide's part chip or techniques, such as \"envelope-delay\". Played as the guide has it.")),
                ("file", string("In place of example and writes: the name of a saved song, such as \"undead-sid-004.sidsong\". Its own register writes are played from `at` for `seconds`.")),
                ("song", object(vec![("type", text("object")), ("description", text("In place of file: the song itself."))])),
                ("at", object(vec![("type", text("number")), ("description", text("With a song: the seconds into it where the stretch starts (a beat times 60 by the tempo). 0 if left out."))])),
                ("chip", string("With a song of several chips: the name of the chip to show. The first if left out.")),
                ("writes", object(vec![("type", text("array")), ("description", text("In place of example: a list of [cycle, register, value]. Cycle 0 is a chip just made; a second is 985248 cycles and a PAL frame 19656. The register is 0 to 24 or its address as text (\"$D404\"); the value 0 to 255, or hexadecimal as text (\"$41\"). Writes of one cycle are made in the order given."))])),
                ("model", string("\"6581\", \"8580\" or \"both\" to compare them in one picture. Left out: the chip the example names, else the 8580.")),
                ("seconds", object(vec![("type", text("number")), ("description", text("How long to play, 0.02 to 10. Left out: 1."))])),
                ("view", object(vec![("type", text("array")), ("description", text("The part of the time the picture and the level list show, [from, to] in cycles: zoom in to see a few milliseconds. Left out: all of it."))])),
                ("read_at", object(vec![("type", text("array")), ("description", text("Cycles to read the chip at exactly, at most 64: each answers with the three envelope levels, the three voice outputs, the filter's output and what a program would read from OSC3 and ENV3."))])),
            ]))]),
        ),
        tool(
            "read_file",
            "A file one of these tools wrote, for when the folder they are in cannot be opened: a song as text, a picture as a picture, a sound as a sound, a .sid file as its bytes. The tools answer with where a file is and never with what is in it; call this only when the contents are needed and the file cannot be opened where it is. Without arguments: the list of files.",
            object(vec![("type", text("object")), ("properties", object(vec![("name", string("The file's name, as the tool that wrote it gave it: \"undead-sid-004.json\". A name, not a path. Leave out for the list.")), ("compact", object(vec![("type", text("boolean")), ("description", text("A fallback, only for a .wav file that cannot be attached by its path and is too large to send: true gives a reduced copy, lower in quality (one channel, half the rate, a quarter of the bytes). Never use it where the file itself can be given."))]))]))]),
        ),
        tool(
            "write_sidsong",
            "Writes any song as a .sidsong file, the one file format for a song: the notes counted out into calls and voices with the chip sounds as a .sidpatch bank inside, and the tracks the whole synth plays (grains among them) with the synth's settings. This is the file to give when the user asks for the song as a file, as JSON or as a .sidsong; these tools play it again as \"file\", and so does the lab page for the chip's part. Read the guide's part 'songs' first (read_guide).",
            object(vec![("type", text("object")), ("properties", object(vec![("song", object(vec![("type", text("object")), ("description", text("The song, as the guide's part 'songs' describes it. It is also saved in the server's folder as a .sidsong file, and the answer gives the file's name."))])), ("file", string("In place of song: the name of a song an earlier call saved, such as \"undead-sid-004.sidsong\". A name, not a path. This is how to go on with a song: never ask for access to the server's folder to edit it.")), ("changes", object(vec![("type", text("array")), ("description", text("With file: changes to make to that song before it is used, each {\"at\": \"tracks/bass/notes\", \"to\": VALUE}; without \"to\" the thing is taken out. The song with the changes is saved under a new name, which the answer gives. See the guide's part 'songs'."))]))]))]),
        ),
        tool(
            "write_project",
            "Writes a song as a DAW project: a REAPER project or an Ableton Live set with a track for each part, its notes on it and the UndeadSID plugin set to the part's sound, grains included. For a user who wants to go on with the song in their DAW with the plugin. The answer lists what of the song a project does not have; tell the user. Read the guide's part 'songs' first (read_guide).",
            object(vec![("type", text("object")), ("properties", object(vec![("daw", string("\"reaper\" for a REAPER project (.rpp), \"live\" for an Ableton Live set (.als).")), ("song", object(vec![("type", text("object")), ("description", text("The song, as the guide's part 'songs' describes it. It is also saved in the server's folder as a .sidsong file, and the answer gives the file's name."))])), ("file", string("In place of song: the name of a song an earlier call saved, such as \"undead-sid-004.sidsong\". A name, not a path. This is how to go on with a song: never ask for access to the server's folder to edit it.")), ("changes", object(vec![("type", text("array")), ("description", text("With file: changes to make to that song before it is used, each {\"at\": \"tracks/bass/notes\", \"to\": VALUE}; without \"to\" the thing is taken out. The song with the changes is saved under a new name, which the answer gives. See the guide's part 'songs'."))]))]))]),
        ),
    ])
}

/// The parameter a model named, by ID or by title (case and spaces aside).
fn setting(key: &str) -> Option<usize> {
    if let Ok(id) = key.trim().parse::<u32>() {
        return params::index_of(id);
    }
    let plain = |name: &str| name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    (0..params::COUNT).find(|&index| params::def(index).is_some_and(|def| plain(def.title) == plain(key)))
}

fn factory(name: &str) -> Result<&'static sid_params::patches::Factory, String> {
    FACTORY.iter().find(|patch| patch.name.eq_ignore_ascii_case(name.trim())).ok_or_else(|| format!("no factory patch is called {name:?}: list_patches gives the names"))
}

fn defaults() -> [i32; params::COUNT] {
    std::array::from_fn(|index| params::def(index).map_or(0, |def| def.default))
}

fn get_patch(arguments: &Value) -> Result<Vec<Value>, String> {
    let name = arguments.get("name").and_then(Value::as_str).ok_or("name is missing")?;
    let patch = factory(name)?;
    let base = defaults();
    let mut members = Vec::new();
    for (index, plain) in patch.plain() {
        if let Some(def) = params::def(index).filter(|_| base[index] != plain) {
            members.push((def.title.to_string(), Value::from(plain as i64)));
        }
    }
    let settings = Value::Object(members);
    Ok(vec![object(vec![("type", text("text")), ("text", text(format!("{}: settings that differ from the defaults, as render takes them.\n{settings}", patch.name)))])])
}

struct Note {
    note: u8,
    on: usize,
    off: usize,
}

fn wav(samples: &[f32]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&((sample.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    out
}

fn render(arguments: &Value, host: &mut dyn Host, count: &mut u32) -> Result<Vec<Value>, String> {
    let mut plain = defaults();
    let mut started = "the defaults".to_string();
    if let Some(name) = arguments.get("patch").and_then(Value::as_str) {
        let patch = factory(name)?;
        for (index, value) in patch.plain() {
            plain[index] = value;
        }
        started = patch.name.to_string();
    }
    let mut changed = Vec::new();
    for (key, value) in arguments.get("settings").and_then(Value::as_object).unwrap_or(&[]) {
        let index = setting(key).ok_or_else(|| format!("no setting is called {key:?}: read_guide with part 'settings' lists them"))?;
        let def = params::def(index).ok_or("no such setting")?;
        let asked = value.as_i64().ok_or_else(|| format!("{key}: the value must be a whole number"))?;
        if asked < def.min as i64 || asked > def.max as i64 {
            return Err(format!("{}: {asked} is outside {} to {}", def.title, def.min, def.max));
        }
        plain[index] = asked as i32;
        changed.push(format!("{} {asked}", def.title));
    }
    let tail = arguments.get("tail").and_then(number).unwrap_or(1.0).clamp(0.0, 10.0);
    let asked = arguments.get("notes").and_then(Value::as_array).ok_or("notes is missing")?;
    if asked.is_empty() || asked.len() > MAX_NOTES {
        return Err(format!("give 1 to {MAX_NOTES} notes"));
    }
    let mut notes = Vec::new();
    for item in asked {
        let note = item.get("note").and_then(Value::as_i64).filter(|n| (0..128).contains(n)).ok_or("a note needs note, a whole number from 0 to 127")?;
        let start = item.get("start").and_then(number).filter(|s| *s >= 0.0).ok_or("a note needs start, in seconds from 0")?;
        let length = item.get("length").and_then(number).filter(|l| *l > 0.0).ok_or("a note needs length, in seconds above 0")?;
        if start + length + tail > MAX_SECONDS {
            return Err(format!("the notes and the tail must end within {MAX_SECONDS} seconds"));
        }
        notes.push(Note { note: note as u8, on: (start * RATE as f64) as usize, off: ((start + length) * RATE as f64) as usize });
    }
    let end = notes.iter().map(|note| note.off).max().unwrap_or(0) + (tail * RATE as f64) as usize;

    let mut player = Player::new(RATE);
    // The grains' note is captured here, where they are switched on: this is no audio thread.
    player.capture_when_switched_on();
    player.set_plain(&plain);
    let mut events: Vec<(usize, bool, u8)> = notes.iter().flat_map(|note| [(note.on, true, note.note), (note.off, false, note.note)]).collect();
    // At one moment a key is let go before one is pressed, so a repeated note is struck again.
    events.sort_by_key(|event| (event.0, event.1));
    let mut samples = vec![0.0f32; end];
    let (mut at, mut next) = (0, 0);
    while at < end {
        while next < events.len() && events[next].0 <= at {
            player.note(events[next].2, events[next].1);
            next += 1;
        }
        let until = events.get(next).map_or(end, |event| event.0.min(end)).max(at + 1).min(end);
        player.render(&mut samples[at..until]);
        at = until;
    }
    let peak = samples.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    let rms = (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len().max(1) as f32).sqrt();

    *count += 1;
    let name = format!("undead-sid-{:03}.wav", *count);
    host.write(&name, &wav(&samples))?;
    let path = host.place(&name);
    let mut said = format!(
        "Wrote {path} ({:.1} s, {} notes, from {started}{}). Peak {peak:.3}, rms {rms:.3}.",
        end as f64 / RATE as f64,
        notes.len(),
        if changed.is_empty() { String::new() } else { format!(" with {}", changed.join(", ")) }
    );
    if peak < 0.05 {
        said.push_str(" That is all but silent: check sustain, the filter's outputs and Level before giving it to the user.");
    }
    if peak > 1.0 {
        said.push_str(" It clips: lower Level.");
    }
    Ok(vec![
        object(vec![("type", text("text")), ("text", text(said))]),
        object(vec![("type", text("resource_link")), ("uri", text(uri_of(&path))), ("name", text(name)), ("mimeType", text("audio/wav"))]),
    ])
}

fn written(host: &mut dyn Host, count: &mut u32, extension: &str, mime: &str, bytes: &[u8], said: String) -> Result<Vec<Value>, String> {
    *count += 1;
    let name = format!("undead-sid-{:03}.{extension}", *count);
    host.write(&name, bytes)?;
    let path = host.place(&name);
    Ok(vec![
        object(vec![("type", text("text")), ("text", text(format!("Wrote {path} ({}). {said}", uri_of(&path))))]),
        object(vec![("type", text("resource_link")), ("uri", text(uri_of(&path))), ("name", text(name)), ("mimeType", text(mime))]),
    ])
}

/// A WAV of these tools as a quarter of its bytes: its channels as one, every two
/// samples as their mean, at half the rate. For sending, not for keeping.
fn compact_wav(bytes: &[u8]) -> Vec<u8> {
    let channels = if bytes.get(22) == Some(&2) { 2 } else { 1 };
    let samples: Vec<i32> = bytes.get(44..).unwrap_or(&[]).chunks_exact(2).map(|pair| i16::from_le_bytes([pair[0], pair[1]]) as i32).collect();
    let mono: Vec<i32> = samples.chunks_exact(channels).map(|frame| frame.iter().sum::<i32>() / channels as i32).collect();
    let rate = song::RATE / 2;
    let data = (mono.len() / 2 * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for pair in mono.chunks_exact(2) {
        out.extend_from_slice(&(((pair[0] + pair[1]) / 2) as i16).to_le_bytes());
    }
    out
}

/// A file's place as a file: URI, which a client on the same machine can open: the
/// path's slashes kept, a drive letter given its slash, anything else outside a URI's
/// plain characters as its bytes in hex. A host that is not on the user's machine would
/// give another kind of URI here.
fn uri_of(path: &str) -> String {
    let path = path.replace('\\', "/");
    let mut uri = String::from(if path.starts_with('/') { "file://" } else { "file:///" });
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'.' | b'_' | b'~' | b':' => uri.push(byte as char),
            _ => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    uri
}

/// A name in the folder and nothing else: no path leads out of it.
fn plain_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 128 && !name.starts_with('.') && !name.contains(['/', '\\']) && name.chars().all(|c| c.is_ascii_alphanumeric() || "._ -".contains(c))
}

/// The most of a file that is sent in one answer: more would fill what a model can hold.
const READ_TEXT_MAX: usize = 1 << 20;
/// The most of a sound that is sent as data: with its coding it stays under the megabyte
/// some clients take in one answer. A longer sound is answered with its URI.
const READ_SOUND_MAX: usize = 700 << 10;

/// A file this server wrote, to whoever cannot open the folder: text as text, a picture
/// as a picture, a sound as a sound, a .sid file as its bytes. Without a name, the list.
fn read_file(arguments: &Value, host: &mut dyn Host) -> Result<Vec<Value>, String> {
    let said = |said: String| vec![object(vec![("type", text("text")), ("text", text(said))])];
    let Some(name) = arguments.get("name").and_then(Value::as_str) else {
        let files = host.list();
        if files.is_empty() {
            return Ok(said("No file has been written yet.".to_string()));
        }
        // By run, the oldest first and this one last; a name is one file among them all.
        let mut runs: Vec<(&str, Vec<String>)> = Vec::new();
        for (run, name, size) in &files {
            if runs.last().is_none_or(|last| last.0 != run) {
                runs.push((run, Vec::new()));
            }
            if let Some(last) = runs.last_mut() {
                last.1.push(format!("- {name} ({size} bytes)"));
            }
        }
        let listed = runs.iter_mut().map(|(run, lines)| {
            lines.sort();
            if run.is_empty() { lines.join("\n") } else { format!("Session {run}:\n{}", lines.join("\n")) }
        });
        return Ok(said(format!("{} files. New files go to {}. Read any of them by its name alone.\n\n{}", files.len(), host.place(""), listed.collect::<Vec<_>>().join("\n\n"))));
    };
    if !plain_name(name) {
        return Err(format!("name is the name of a file the server wrote, not a path: {name:?} is not one. Call read_file without arguments for the list"));
    }
    let bytes = host.read(name)?;
    let (path, kind) = (host.place(name), name.rsplit('.').next().unwrap_or(""));
    let too_large = |most: usize| format!("{name} is {} bytes, more than the {most} that are sent in one answer. It is at {path}", bytes.len());
    match kind {
        "json" | "sidsong" => {
            if bytes.len() > READ_TEXT_MAX {
                return Err(too_large(READ_TEXT_MAX));
            }
            Ok(said(String::from_utf8_lossy(&bytes).into_owned()))
        }
        "png" => Ok(vec![object(vec![("type", text("image")), ("data", text(base64(&bytes))), ("mimeType", text("image/png"))])]),
        // A sound is its URI, for a user at this machine. For one who is not, the data: a
        // short sound as it is, a long one only when asked for and then as a compact copy,
        // since data in an answer is refused above some size, or counted against what a
        // model can hold. As a resource's bytes, the way a .sid file goes.
        "wav" => {
            let seconds = bytes.len().saturating_sub(44) as f64 / (song::RATE as f64 * 2.0 * if bytes.get(22) == Some(&2) { 2.0 } else { 1.0 });
            let compact = arguments.get("compact") == Some(&Value::Bool(true));
            let blob = |bytes: &[u8]| object(vec![("type", text("resource")), ("resource", object(vec![("uri", text(uri_of(&path))), ("mimeType", text("audio/wav")), ("blob", text(base64(bytes)))]))]);
            let link = object(vec![("type", text("resource_link")), ("uri", text(uri_of(&path))), ("name", text(name.to_string())), ("mimeType", text("audio/wav"))]);
            if compact {
                let small = compact_wav(&bytes);
                return Ok(vec![object(vec![("type", text("text")), ("text", text(format!("{name} as a reduced copy, a fallback for where the file itself cannot be given: one channel, 22050 Hz, {} bytes, {seconds:.0} s. It is lower in quality than the song: no stereo, and nothing above 11 kHz. The file at {path} is the song as rendered. If you send this copy, tell the user it is a reduced one and where the real file is.", small.len())))]), blob(&small)]);
            }
            if bytes.len() <= READ_SOUND_MAX {
                return Ok(vec![object(vec![("type", text("text")), ("text", text(format!("{name} is at {path} ({}), {} bytes, {seconds:.0} s.", uri_of(&path), bytes.len())))]), link, blob(&bytes)]);
            }
            Ok(vec![
                object(vec![("type", text("text")), ("text", text(format!("{name} is at {path} ({}), {} bytes, {seconds:.0} s: too large to send as it is. If the user is at the machine this server runs on, the link is all they need. If you can copy or attach the file by its path, do that, and if the folder may not be read, ask the user for read-only access to it. Only if neither works, as a fallback: read_file again with \"compact\": true gives a reduced copy, lower in quality (one channel, half the rate), about {} bytes, to save as a file and send. If that is refused as too large, send a snippet (render_song with from and seconds) and say that the whole song is on the machine.", uri_of(&path), bytes.len(), bytes.len() / 4)))]),
                link,
            ])
        }
        "sid" => Ok(vec![object(vec![("type", text("resource")), ("resource", object(vec![("uri", text(uri_of(&path))), ("mimeType", text("audio/prs.sid")), ("blob", text(base64(&bytes)))]))])]),
        // A project is for a DAW on the machine the server runs on: its place, not its bytes.
        "rpp" | "als" => Ok(vec![
            object(vec![("type", text("text")), ("text", text(format!("{name} is at {path} ({}), {} bytes: a project for {}, to open there. It is not sent as data.", uri_of(&path), bytes.len(), if kind == "rpp" { "REAPER" } else { "Ableton Live" })))]),
            object(vec![("type", text("resource_link")), ("uri", text(uri_of(&path))), ("name", text(name.to_string())), ("mimeType", text("application/octet-stream"))]),
        ]),
        _ => Err(format!("{name} is not a file this server wrote")),
    }
}

/// One change to a kept song: `{"at": "tracks/bass/notes", "to": VALUE}` puts the value
/// there, and without `to` what is there is taken out. The way is names and numbers with
/// / between: a member of an object by its name, an item of a list by its number from 0
/// or, where the items have names (tracks), by its name; `-` is a new item at the end.
fn change(song: &mut Value, one: &Value) -> Result<(), String> {
    let way = one.get("at").and_then(Value::as_str).ok_or("a change is {\"at\": \"tracks/bass/notes\", \"to\": VALUE}, or without \"to\" to take something out")?;
    let steps: Vec<&str> = way.split('/').filter(|step| !step.is_empty()).collect();
    let Some((last, before)) = steps.split_last() else { return Err("at is empty".to_string()) };
    let item = |items: &[Value], step: &str| -> Option<usize> { step.parse::<usize>().ok().filter(|index| *index < items.len()).or_else(|| items.iter().position(|item| item.get("name").and_then(Value::as_str) == Some(step))) };
    let mut here = song;
    for (depth, step) in before.iter().enumerate() {
        let gone = || format!("{way}: there is no {step:?} at {:?}", before[..depth].join("/"));
        here = match here {
            Value::Object(members) => members.iter_mut().find(|(key, _)| key == step).map(|(_, value)| value).ok_or_else(gone)?,
            Value::Array(items) => {
                let index = item(items, step).ok_or_else(gone)?;
                &mut items[index]
            }
            _ => return Err(gone()),
        };
    }
    let to = one.get("to").cloned();
    match here {
        Value::Object(members) => {
            let found = members.iter().position(|(key, _)| key == last);
            match (found, to) {
                (Some(index), Some(to)) => members[index].1 = to,
                (None, Some(to)) => members.push((last.to_string(), to)),
                (Some(index), None) => drop(members.remove(index)),
                (None, None) => return Err(format!("{way}: there is no {last:?} to take out")),
            }
        }
        Value::Array(items) => match (item(items, last), to) {
            (Some(index), Some(to)) => items[index] = to,
            (None, Some(to)) if *last == "-" => items.push(to),
            (Some(index), None) => drop(items.remove(index)),
            (None, _) => return Err(format!("{way}: the list has no item {last:?} (a number from 0, an item's name, or - for a new one at the end)")),
        },
        _ => return Err(format!("{way}: what is at {:?} has no parts", before.join("/"))),
    }
    Ok(())
}

/// The song a call is about: sent with it, and then saved in the folder, or read from a
/// file there. With it, what to say about the file.
fn song_of(arguments: &Value, host: &mut dyn Host, count: &mut u32) -> Result<(song::Song, String, String), String> {
    // A song is kept as one file, a .sidsong, with the song as it was written inside.
    let mut keep = |song: &song::Song, written: &Value, host: &mut dyn Host| -> Result<String, String> {
        let text = song.sidsong_text(Some(written))?;
        *count += 1;
        let name = format!("undead-sid-{:03}.sidsong", *count);
        host.write(&name, text.as_bytes())?;
        Ok(name)
    };
    let changes = arguments.get("changes").and_then(Value::as_array).filter(|changes| !changes.is_empty());
    match (arguments.get("song"), arguments.get("file").and_then(Value::as_str)) {
        // A whole .sidsong given: kept as it came.
        (Some(sent), None) if sent.get("sidsong").is_some() => {
            let text = format!("{sent}\n");
            let (song, _) = song::Song::of_sidsong(&text)?;
            *count += 1;
            let name = format!("undead-sid-{:03}.sidsong", *count);
            host.write(&name, text.as_bytes())?;
            Ok((song, format!(" The song is saved as {name}: give \"file\": \"{name}\" in place of the song from now on."), name))
        }
        (Some(sent), None) => {
            let song = song::Song::read(sent)?;
            // A song that is no .sidsong (tracks on more than three chips) is still
            // played: it is only not kept, and has no name to go on from.
            match keep(&song, sent, host) {
                Ok(name) => Ok((song, format!(" The song is saved as {name}: give \"file\": \"{name}\" in place of the song from now on."), name)),
                Err(why) => Ok((song, format!(" THE SONG WAS NOT KEPT, since it cannot be a .sidsong file ({why}): send it whole again to go on with it, or bring its tracks onto at most three chips."), String::new())),
            }
        }
        (None, Some(name)) => {
            let old = name.ends_with(".json");
            if !plain_name(name) || !(old || name.ends_with(".sidsong")) {
                return Err(format!("file is the name of a .sidsong file in the server's folder, not a path: {name:?} is not one"));
            }
            let bytes = host.read(name)?;
            let text = core::str::from_utf8(&bytes).map_err(|_| format!("{name} is not text"))?;
            // The song as it was written: inside a .sidsong, or all of a file of the older kind.
            let (song, written) = match old {
                true => {
                    let value = json::parse(text).map_err(|error| format!("{name} is not JSON: {error}"))?;
                    (song::Song::read(&value).map_err(|why| format!("{name}: {why}"))?, Some(value))
                }
                false => song::Song::of_sidsong(text).map_err(|why| format!("{name}: {why}"))?,
            };
            let Some(changes) = changes else {
                return match (old, &written) {
                    (true, Some(written)) => {
                        let kept = keep(&song, written, host)?;
                        Ok((song, format!(" The song was read from {name} and is saved as {kept}: give \"file\": \"{kept}\" from now on."), kept))
                    }
                    _ => Ok((song, format!(" The song was read from {name}."), name.to_string())),
                };
            };
            let Some(mut value) = written else {
                return Err(format!("{name} cannot be changed here: it does not have the song as these tools take it inside (it was made by another program, or changed since it was written), so it is played as it is. No change was made"));
            };
            // The song with changes made to it, kept as a new file: the one it was made
            // from stays as it was.
            for (at, one) in changes.iter().enumerate() {
                change(&mut value, one).map_err(|why| format!("change {}: {why}. No change was made", at + 1))?;
            }
            let song = song::Song::read(&value).map_err(|why| format!("{name} with the changes: {why}. No change was kept"))?;
            let kept = keep(&song, &value, host)?;
            Ok((song, format!(" The song is {name} with {} change{}, saved as {kept}: give \"file\": \"{kept}\" from now on.", changes.len(), if changes.len() == 1 { "" } else { "s" }), kept))
        }
        (Some(_), Some(_)) => Err("give song or file, not both".to_string()),
        (None, None) => Err("give the song, or the name of a file that holds it".to_string()),
    }
}

fn render_song(arguments: &Value, host: &mut dyn Host, count: &mut u32, played: &mut song::Kept) -> Result<Vec<Value>, String> {
    let (mut song, kept, _) = song_of(arguments, host, count)?;
    // A part of it: some tracks alone, a stretch of it, or both.
    let only: Vec<&str> = arguments.get("only").and_then(Value::as_array).unwrap_or(&[]).iter().map(|name| name.as_str().ok_or("only is a list of track names")).collect::<Result<_, _>>()?;
    if !only.is_empty() {
        song.only(&only)?;
    }
    let seconds = |name: &str| match arguments.get(name) {
        None => Ok(None),
        Some(Value::Number(number)) => number.text().parse::<f64>().ok().filter(|n| *n >= 0.0).map(Some).ok_or_else(|| format!("{name} is a number of seconds")),
        Some(_) => Err(format!("{name} is a number of seconds")),
    };
    let stretch = (seconds("from")?, seconds("seconds")?);
    let shown = {
        let from = stretch.0.unwrap_or(0.0).min(song.seconds());
        (from, stretch.1.map_or(song.seconds(), |seconds| (from + seconds).min(song.seconds())))
    };
    let roll = if shown.1 > shown.0 { Some(song.roll(shown.0, shown.1)?) } else { None };
    let part = !only.is_empty() || stretch != (None, None);
    // Only what the stretch needs is played: a track of grains is a chip for every grain.
    let asked = {
        let from = (stretch.0.unwrap_or(0.0) * song::RATE as f64) as usize;
        (from, stretch.1.map_or(usize::MAX, |seconds| from.saturating_add((seconds * song::RATE as f64) as usize)))
    };
    let whole = (song.seconds() * song::RATE as f64) as usize + 1;
    let (mut left, mut right, alone) = song.render_stretch(asked.0.min(whole), asked.1, played)?;
    if stretch != (None, None) {
        let from = asked.0.min(left.len());
        let to = asked.1.min(left.len());
        if to <= from {
            return Err(format!("from and seconds are within the song's {:.1} s", left.len() as f64 / song::RATE as f64));
        }
        (left, right) = (left[from..to].to_vec(), right[from..to].to_vec());
    }
    let peak = left.iter().chain(&right).fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    let rms = (left.iter().chain(&right).map(|sample| sample * sample).sum::<f32>() / (left.len() * 2).max(1) as f32).sqrt();
    // Scaled down as a whole where it would clip: a chip's filter can pass full scale,
    // and clipping is not the chip.
    let gain = if peak > 0.98 { 0.98 / peak } else { 1.0 };
    let (left, right): (Vec<f32>, Vec<f32>) = (left.iter().map(|sample| sample * gain).collect(), right.iter().map(|sample| sample * gain).collect());
    let mut said = format!("{:.1} s. Peak {:.3}, rms {:.3}.", left.len() as f64 / song::RATE as f64, peak * gain, rms * gain);
    if gain < 1.0 {
        said.push_str(&format!(" The mix was turned down to {:.0} % as a whole, since it would have clipped.", gain * 100.0));
    }
    if peak < 0.05 {
        said.push_str(" That is all but silent: check the sounds' sustain, the chips' volume and the filters before giving it to the user.");
    }
    // Each voice on its own, so that the balance can be judged without the sound.
    if part {
        said.push_str(&format!(" This is a part of the song for listening to{}{}: the whole song is another call's.", if only.is_empty() { String::new() } else { format!(", the tracks {} alone (a voice they share with others is theirs here, and a filter the others drove is not driven)", only.join(", ")) }, stretch.0.map_or(String::new(), |from| format!(", from {from:.1} s"))));
    }
    if alone.len() > 1 && !part {
        said.push_str(&format!("\nHow loud each voice is on its own, before the filter, the volume and its chip's level (rms; a voice at full level all the time is about 0.6): {}.", alone.iter().map(|(name, _, rms)| format!("{name} {rms:.2}")).collect::<Vec<_>>().join("; ")));
    }
    let why = song.in_the_way();
    said.push_str(&match (why.is_empty(), if part { None } else { song.fits()? }) {
        (true, Some((true, fits))) => format!("\n{fits} write_sid writes it with this same sound."),
        (true, Some((false, fits))) => format!("\n{fits} write_sid writes as much of it as fits and says so; that is fine unless the user wants the whole song as a .sid file."),
        (true, None) => String::new(),
        (false, _) if part => String::new(),
        (false, _) => format!("\nIt cannot be a .sid file as it is:\n- {}", why.join("\n- ")),
    });
    said.push_str(&kept);
    let mut content = written(host, count, "wav", "audio/wav", &song::wav(&left, Some(&right)), said)?;
    if let Some(roll) = roll {
        content.extend(written(host, count, "png", "image/png", &roll, "The same stretch as a piano roll: a lane for each chip's voice and each plugin track, time across, pitch up (the lowest and highest note named at the left, a line at each C), a colour a track with its name at the left, an upright line at every fourth beat with the bar's number above. Look at it yourself with read_file.".to_string())?);
        if !part {
            content.push(object(vec![("type", text("text")), ("text", text("To hand the song over: put the WAV itself in front of the user, not only its place. If you can copy or attach a file by its path, do that with this WAV, the piano roll and the .sid file, and if the folder may not be read, ask the user once for read-only access to it; only without that, read_file has a reduced copy of the sound as a fallback (compact). Not the .sid file alone. See 'Handing a song over' in the guide's part 'songs'."))]));
        }
    }
    Ok(content)
}

fn write_sid(arguments: &Value, host: &mut dyn Host, count: &mut u32) -> Result<Vec<Value>, String> {
    let (song, kept, _) = song_of(arguments, host, count)?;
    let (file, mut said) = song.sid().map_err(|why| format!("{why}{kept}"))?;
    said.push_str(&kept);
    if song.title.is_empty() {
        said.push_str(" The file has no title: give the song one.");
    }
    written(host, count, "sid", "audio/prs.sid", &file, said)
}

fn read_guide(arguments: &Value) -> Result<Vec<Value>, String> {
    let said = match arguments.get("part").and_then(Value::as_str) {
        None => GUIDE.iter().map(|(name, about, _)| format!("- {name}: {about}")).collect::<Vec<_>>().join("\n"),
        Some("settings") => settings_guide(),
        Some(part) => GUIDE.iter().find(|(name, _, _)| *name == part).map(|(_, _, body)| body.to_string()).ok_or_else(|| format!("the guide has no part {part:?}: call read_guide without arguments for the list"))?,
    };
    let said = match arguments.get("section").and_then(Value::as_str) {
        Some(name) => section(&said, name)?,
        None => said,
    };
    Ok(vec![object(vec![("type", text("text")), ("text", text(said))])])
}

fn call(parameters: &Value, host: &mut dyn Host, count: &mut u32, kept: &mut song::Kept) -> Result<Vec<Value>, String> {
    let empty = Value::Object(Vec::new());
    let arguments = parameters.get("arguments").unwrap_or(&empty);
    match parameters.get("name").and_then(Value::as_str) {
        Some("read_guide") => read_guide(arguments),
        Some("list_patches") => Ok(vec![object(vec![("type", text("text")), ("text", text(FACTORY.iter().map(|patch| patch.name).collect::<Vec<_>>().join("\n")))])]),
        Some("get_patch") => get_patch(arguments),
        Some("render") => render(arguments, host, count),
        Some("render_song") => render_song(arguments, host, count, kept),
        Some("write_sid") => write_sid(arguments, host, count),
        Some("write_project") => {
            let (song, kept, _) = song_of(arguments, host, count)?;
            let (live, extension, opens) = match arguments.get("daw").and_then(Value::as_str) {
                Some("reaper") => (false, "rpp", "REAPER"),
                Some("live") => (true, "als", "Ableton Live"),
                _ => return Err(format!("daw is \"reaper\" or \"live\".{kept}")),
            };
            let made = sid_params::songfile::project(&song.whole()?, live).map_err(|why| format!("{why}.{kept}"))?;
            let lost = match made.lost.is_empty() {
                true => " Everything the song has is in it.".to_string(),
                false => format!("\nNOT IN THE PROJECT, tell the user:\n- {}", made.lost.join("\n- ")),
            };
            written(host, count, extension, "application/octet-stream", &made.bytes, format!("The song as a project for {opens}: {} track{}, each with its notes and an UndeadSID plugin set to its sound ({}). It needs the UndeadSID plugin installed. It is a start to work on in the DAW and will not sound exactly as the WAV does: every track is an instrument of its own there. Written for REAPER 7 and Live 12; no other version was tried.{lost}{kept}", made.tracks.len(), if made.tracks.len() == 1 { "" } else { "s" }, made.tracks.join(", ")))
        }
        Some("read_file") => read_file(arguments, host),
        Some("play_registers") => {
            // A stretch of a song in place of an example or writes.
            let (given, kept) = match arguments.get("song").is_some() || arguments.get("file").is_some() {
                false => (None, String::new()),
                true => {
                    let (song, kept, _) = song_of(arguments, host, count)?;
                    let number = |name: &str, default: f64| match arguments.get(name) {
                        None => Ok(default),
                        Some(Value::Number(number)) => number.text().parse::<f64>().map_err(|_| format!("{name} is a number of seconds")),
                        Some(_) => Err(format!("{name} is a number of seconds")),
                    };
                    let (at, seconds) = (number("at", 0.0)?, number("seconds", 1.0)?);
                    let (writes, chip, model) = song.stretch(arguments.get("chip").and_then(Value::as_str), at, seconds)?;
                    // The writes themselves, call by call, where they are few enough to read.
                    let mut list = String::new();
                    if writes.len() <= 240 {
                        list += "\nThe writes, as the song makes them (register = value; a call is 20 ms):\n- held at the start:";
                        let mut call = None;
                        for (cycle, register, value) in &writes {
                            if *cycle >= 25 && call != Some(cycle / 19_656) {
                                call = Some(cycle / 19_656);
                                list += &format!("\n- call {} (cycle {}):", cycle / 19_656, cycle / 19_656 * 19_656);
                            }
                            list += &format!(" $D4{register:02X}=${value:02X}");
                        }
                    } else {
                        list += &format!("\nThe stretch has {} writes, too many to list: ask for 0.2 s or less to read them one by one.", writes.len());
                    }
                    (Some((writes, format!("SONG AT {at:.2} S  CHIP {}", chip.to_uppercase()), model)), format!("{list}\n This is the song's chip {chip} from {at:.2} s on, as the song's own register writes: cycle 0 of the picture is that moment, where the registers are written as the song has them then, so a note held from before starts anew there. The rows are the chip's voices 1 to 3; render_song's answer says which tracks are on which.{kept}"))
                }
            };
            let mut made = probe::play(arguments, given)?;
            made.said += &kept;
            let mut content = Vec::new();
            let mut files = Vec::new();
            for (chip, sound) in &made.sounds {
                let mut one = written(host, count, "wav", "audio/wav", sound, format!("The sound on the {chip}."))?;
                files.push(one.remove(0).get("text").and_then(Value::as_str).unwrap_or("").to_string());
                content.extend(one);
            }
            let mut one = written(host, count, "png", "image/png", &made.picture, "The picture.".to_string())?;
            files.push(one.remove(0).get("text").and_then(Value::as_str).unwrap_or("").to_string());
            content.extend(one);
            content.insert(0, object(vec![("type", text("text")), ("text", text(format!("{}\n\n{}", made.said, files.join("\n"))))]));
            Ok(content)
        }
        Some("write_sidsong") => {
            // The file is the one the song is kept as: nothing more is written.
            let (song, kept, name) = song_of(arguments, host, count)?;
            if name.is_empty() {
                return Err(kept.trim().to_string());
            }
            let inside = match song.as_it_stands() {
                true => "It is played as it stands: it does not have the song as these tools take one inside (another program wrote it, or it was changed since), so \"changes\" cannot be made to it.",
                false => "Counted out into calls, voices and moves for any program that reads the format, and with the song as you wrote it inside, so that nothing is lost and \"changes\" go on from it.",
            };
            let synth = song.for_the_synth();
            let tracks = match synth.is_empty() {
                true => String::new(),
                false => format!(" It has {} as {} the whole synth plays, with the synth's settings: these tools play them, and a program that has only the chip (the lab page, a .sid file made from it) plays the rest and leaves them out.", synth.join(", "), if synth.len() == 1 { "a track" } else { "tracks" }),
            };
            let path = host.place(&name);
            Ok(vec![
                object(vec![("type", text("text")), ("text", text(format!("The song's file is {path} ({}): a .sidsong, the format of the undead-sid project (a draft), with all of the song in it. {inside} This is the file to give to the user and to keep.{tracks}{kept}", uri_of(&path))))]),
                object(vec![("type", text("resource_link")), ("uri", text(uri_of(&path))), ("name", text(name)), ("mimeType", text("application/json"))]),
            ])
        }
        other => Err(format!("no tool is called {other:?}")),
    }
}

/// The answer to one request, or None for a notification.
fn answer(message: &Value, host: &mut dyn Host, count: &mut u32, kept: &mut song::Kept) -> Option<Value> {
    let id = message.get("id")?.clone();
    let empty = Value::Object(Vec::new());
    let parameters = message.get("params").unwrap_or(&empty);
    let result = match message.get("method").and_then(Value::as_str) {
        Some("initialize") => {
            let asked = parameters.get("protocolVersion").and_then(Value::as_str).unwrap_or(REVISION);
            Ok(object(vec![
                ("protocolVersion", text(if KNOWN.contains(&asked) { asked } else { REVISION })),
                ("capabilities", object(vec![("tools", Value::Object(Vec::new()))])),
                ("serverInfo", object(vec![("name", text("undead-sid")), ("title", text("UndeadSID")), ("version", text(env!("CARGO_PKG_VERSION")))])),
                ("instructions", text("UndeadSID plays the Commodore 64's SID chip. Call read_guide with part 'start' before the first use of the other tools.")),
            ]))
        }
        Some("ping") => Ok(Value::Object(Vec::new())),
        Some("tools/list") => Ok(object(vec![("tools", tools())])),
        Some("tools/call") => Ok(match call(parameters, host, count, kept) {
            Ok(content) => object(vec![("content", Value::Array(content))]),
            // A tool that failed is an answer the model reads, not a protocol error.
            Err(why) => object(vec![("content", Value::Array(vec![object(vec![("type", text("text")), ("text", text(why))])])), ("isError", Value::Bool(true))]),
        }),
        Some(other) => Err((-32601, format!("method {other} is not known here"))),
        None => Err((-32600, "no method".to_string())),
    };
    Some(match result {
        Ok(result) => object(vec![("jsonrpc", text("2.0")), ("id", id), ("result", result)]),
        Err((code, why)) => object(vec![("jsonrpc", text("2.0")), ("id", id), ("error", object(vec![("code", Value::from(code as i64)), ("message", text(why))]))]),
    })
}

/// A server: what it has counted, between its lines.
pub struct Server {
    count: u32,
    /// What render_song played, for the next call that asks for the same.
    kept: song::Kept,
}

impl Server {
    /// `count`: the highest number among the folder's files ([number_of]), 0 for none.
    pub fn new(count: u32) -> Server {
        Server { count, kept: song::Kept::default() }
    }

    /// The answer to one line a client sent, as a line without its end; None where the
    /// line asks for none (a notification, an empty line).
    pub fn line(&mut self, line: &str, host: &mut dyn Host) -> Option<String> {
        if line.trim().is_empty() {
            return None;
        }
        let reply = match json::parse(line) {
            Ok(message) => answer(&message, host, &mut self.count, &mut self.kept),
            Err(error) => Some(object(vec![("jsonrpc", text("2.0")), ("id", Value::Null), ("error", object(vec![("code", Value::from(-32700)), ("message", text(format!("not JSON: {error}")))]))])),
        };
        // Display writes one line: a newline in a string is written as an escape.
        reply.map(|reply| reply.to_string())
    }
}

// ---- as wasm, for a host program (undead-sid-mcp.mjs) ---------------------------

/// The server as wasm32-unknown-unknown: the host program reads stdin, gives each line
/// here and writes the answer; files are its own to write and read, asked for through
/// two imports. Single-threaded, so the statics are sound.
#[cfg(target_arch = "wasm32")]
mod wasm {
    use core::ptr::addr_of_mut;

    use super::{Host, Server};

    static mut INPUT: Vec<u8> = Vec::new();
    static mut OUTPUT: String = String::new();
    static mut FOLDER: String = String::new();
    static mut SERVER: Option<Server> = None;

    #[link(wasm_import_module = "host")]
    extern "C" {
        /// Writes the file: 0, or anything else where it could not.
        fn write(name: *const u8, name_length: u32, data: *const u8, length: u32) -> i32;
        /// Reads the file into the input ([mcp_input]): its length, or below 0.
        fn read(name: *const u8, name_length: u32) -> i32;
        /// The files that can be read into the input, a line each, oldest run first: the
        /// run, a tab, the name, a tab and the size in bytes. The length of that, or
        /// below 0.
        fn list() -> i32;
        /// The whole path of a file of that name into the input, where one was found:
        /// its length, or 0 for a name no run has.
        fn place(name: *const u8, name_length: u32) -> i32;
    }

    struct Folder;

    impl Host for Folder {
        fn write(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
            match unsafe { write(name.as_ptr(), name.len() as u32, bytes.as_ptr(), bytes.len() as u32) } {
                0 => Ok(()),
                _ => Err(format!("{name} could not be written into the server's folder")),
            }
        }

        fn read(&mut self, name: &str) -> Result<Vec<u8>, String> {
            let length = unsafe { read(name.as_ptr(), name.len() as u32) };
            let input = unsafe { &*addr_of_mut!(INPUT) };
            usize::try_from(length).ok().filter(|length| *length <= input.len()).map(|length| input[..length].to_vec()).ok_or_else(|| format!("{name} could not be read from the server's folder"))
        }

        fn place(&self, name: &str) -> String {
            // Where the host found it, or in this run's folder.
            let length = unsafe { place(name.as_ptr(), name.len() as u32) };
            let input = unsafe { &*addr_of_mut!(INPUT) };
            match usize::try_from(length).ok().filter(|length| *length > 0 && *length <= input.len()) {
                Some(length) => String::from_utf8_lossy(&input[..length]).into_owned(),
                None => format!("{}{name}", unsafe { &*addr_of_mut!(FOLDER) }),
            }
        }

        fn list(&mut self) -> Vec<(String, String, u64)> {
            let length = unsafe { list() };
            let input = unsafe { &*addr_of_mut!(INPUT) };
            let Some(text) = usize::try_from(length).ok().filter(|length| *length <= input.len()).map(|length| String::from_utf8_lossy(&input[..length]).into_owned()) else { return Vec::new() };
            text.lines().filter_map(|line| { let mut parts = line.split('\t'); Some((parts.next()?.to_string(), parts.next()?.to_string(), parts.next()?.parse().ok()?)) }).collect()
        }
    }

    /// Room for `length` bytes of input; null for more than 64 MB.
    #[no_mangle]
    pub extern "C" fn mcp_input(length: u32) -> *mut u8 {
        let input = unsafe { &mut *addr_of_mut!(INPUT) };
        if length > 1 << 26 {
            return core::ptr::null_mut();
        }
        if input.len() < length as usize {
            input.resize(length as usize, 0);
        }
        input.as_mut_ptr()
    }

    /// Starts a server. The input's first `length` bytes are the folder as the user
    /// should read it, with the separator at its end; `count` is the highest number
    /// among its files ([super::number_of]'s rule, done by the host).
    #[no_mangle]
    pub extern "C" fn mcp_start(length: u32, count: u32) {
        let input = unsafe { &*addr_of_mut!(INPUT) };
        unsafe {
            *addr_of_mut!(FOLDER) = String::from_utf8_lossy(&input[..(length as usize).min(input.len())]).into_owned();
            *addr_of_mut!(SERVER) = Some(Server::new(count));
        }
    }

    /// One line of the client, the input's first `length` bytes: 1 with the answer at
    /// [mcp_output], 0 where there is none to send.
    #[no_mangle]
    pub extern "C" fn mcp_line(length: u32) -> i32 {
        // A copy: a tool may read a file into the input while the line is in use.
        let line = {
            let input = unsafe { &*addr_of_mut!(INPUT) };
            String::from_utf8_lossy(&input[..(length as usize).min(input.len())]).into_owned()
        };
        let Some(server) = (unsafe { &mut *addr_of_mut!(SERVER) }) else { return 0 };
        match server.line(&line, &mut Folder) {
            Some(reply) => {
                unsafe { *addr_of_mut!(OUTPUT) = reply };
                1
            }
            None => 0,
        }
    }

    #[no_mangle]
    pub extern "C" fn mcp_output() -> *const u8 {
        unsafe { &*addr_of_mut!(OUTPUT) }.as_ptr()
    }

    #[no_mangle]
    pub extern "C" fn mcp_output_length() -> u32 {
        unsafe { &*addr_of_mut!(OUTPUT) }.len() as u32
    }
}
