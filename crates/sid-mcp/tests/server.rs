//! The server as a client meets it: lines in, lines out, files into a folder that is
//! here a map in memory. What the tools write is checked for being there and being the
//! kind of file it says, not for how it sounds.

use std::collections::BTreeMap;

use sid_mcp::{Host, Server};
use sid_player::json::{self, Value};

/// A song for one chip with two patterns placed nine times, written for these tests, and
/// the same song with every note written out.
const PATTERNS: &str = include_str!("song-patterns.json");
const WRITTEN_OUT: &str = include_str!("song-written-out.json");
/// A voice of the chip and a track of grains, which the whole synth plays; and that track alone.
const GRAINS: &str = include_str!("song-grains.json");
const GRAINS_ALONE: &str = include_str!("song-grains-alone.json");
/// Tracks on four chips: more than a .sidsong file has.
const FOUR_CHIPS: &str = include_str!("song-four-chips.json");

#[derive(Default)]
struct Folder(BTreeMap<String, Vec<u8>>);

impl Host for Folder {
    fn write(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.0.insert(name.to_string(), bytes.to_vec());
        Ok(())
    }
    fn read(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self.0.get(name).cloned().ok_or_else(|| format!("{name} is not there"))
    }
    fn place(&self, name: &str) -> String {
        format!("/the folder/{name}")
    }
    fn list(&mut self) -> Vec<(String, String, u64)> {
        self.0.iter().map(|(name, bytes)| (String::new(), name.clone(), bytes.len() as u64)).collect()
    }
}

/// What a tool answered: whether it refused, its text, and its content.
struct Answer {
    refused: bool,
    text: String,
    content: Vec<Value>,
}

impl Answer {
    /// The content items of a type.
    fn of(&self, kind: &str) -> Vec<&Value> {
        self.content.iter().filter(|item| item.get("type").and_then(Value::as_str) == Some(kind)).collect()
    }
}

fn call(server: &mut Server, folder: &mut Folder, tool: &str, arguments: &str) -> Answer {
    let line = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{tool}","arguments":{arguments}}}}}"#);
    let answer = json::parse(&server.line(&line, folder).expect("a call is answered")).expect("the answer is JSON");
    let result = answer.get("result").unwrap_or_else(|| panic!("{tool}: no result in {line}"));
    let content = result.get("content").and_then(Value::as_array).expect("content").to_vec();
    let text = content.iter().filter_map(|item| item.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n");
    Answer { refused: result.get("isError").and_then(Value::as_bool) == Some(true), text, content }
}

/// The names of the files of a kind, in the order they were written.
fn files(folder: &Folder, extension: &str) -> Vec<String> {
    folder.0.keys().filter(|name| name.ends_with(extension)).cloned().collect()
}

fn names(list: &Value) -> Vec<String> {
    list.as_array().expect("a list").iter().map(|tool| tool.get("name").and_then(Value::as_str).expect("a name").to_string()).collect()
}

#[test]
fn the_tools_are_those_the_bundle_names() {
    let (mut server, mut folder) = (Server::new(0), Folder::default());
    let listed = json::parse(&server.line(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#, &mut folder).unwrap()).unwrap();
    let mut served = names(listed.get("result").and_then(|result| result.get("tools")).expect("tools"));
    let manifest = json::parse(include_str!("../manifest.json")).expect("the manifest is JSON");
    let mut named = names(manifest.get("tools").expect("the manifest's tools"));
    served.sort();
    named.sort();
    assert_eq!(served, named, "crates/sid-mcp/manifest.json names the tools by hand: keep it in step");
    assert_eq!(served.len(), 10);
}

#[test]
fn a_line_that_is_no_request_does_not_stop_the_server() {
    let (mut server, mut folder) = (Server::new(0), Folder::default());
    assert!(server.line("", &mut folder).is_none());
    assert!(server.line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, &mut folder).is_none());
    let answer = server.line("this is not JSON", &mut folder).expect("an error is an answer");
    assert!(json::parse(&answer).unwrap().get("error").is_some());
    let started = server.line(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#, &mut folder).unwrap();
    assert!(started.contains("UndeadSID"));
    assert!(call(&mut server, &mut folder, "no_such_tool", "{}").refused);
}

#[test]
fn the_guide_is_served_by_part_and_by_section() {
    let (mut server, mut folder) = (Server::new(0), Folder::default());
    for part in ["start", "settings", "grains", "songs", "chip", "techniques"] {
        let answer = call(&mut server, &mut folder, "read_guide", &format!(r#"{{"part":"{part}"}}"#));
        assert!(!answer.refused && answer.text.len() > 500, "{part}");
    }
    let section = call(&mut server, &mut folder, "read_guide", r#"{"part":"songs","section":"Patterns"}"#);
    assert!(!section.refused && section.text.contains("\"play\""));
    let wrong = call(&mut server, &mut folder, "read_guide", r#"{"part":"songs","section":"No such heading"}"#);
    assert!(wrong.refused && wrong.text.contains("Patterns"), "a wrong section is answered with the sections there are");
    assert!(call(&mut server, &mut folder, "read_guide", r#"{"part":"nothing"}"#).refused);
    assert!(folder.0.is_empty(), "reading writes nothing");
}

#[test]
fn every_example_of_the_guide_plays() {
    let (mut server, mut folder) = (Server::new(0), Folder::default());
    let guide = [sid_core::guide::CHIP, sid_core::guide::TECHNIQUES].concat();
    let examples: Vec<&str> = guide.split("**Example `").skip(1).filter_map(|rest| rest.split('`').next()).collect();
    assert!(examples.len() >= 20, "the guide has {} examples", examples.len());
    for example in examples {
        let before = folder.0.len();
        let answer = call(&mut server, &mut folder, "play_registers", &format!(r#"{{"example":"{example}"}}"#));
        assert!(!answer.refused, "{example}: {}", answer.text);
        assert!(folder.0.len() >= before + 2, "{example}: a sound and a picture");
    }
    for name in files(&folder, ".png") {
        assert!(folder.0[&name].starts_with(b"\x89PNG\r\n\x1a\n"), "{name}");
    }
    for name in files(&folder, ".wav") {
        assert!(folder.0[&name].starts_with(b"RIFF"), "{name}");
    }
    let wrong = call(&mut server, &mut folder, "play_registers", r#"{"example":"no-such-example"}"#);
    assert!(wrong.refused);
}

#[test]
fn a_song_is_rendered_written_changed_and_shown() {
    let (mut server, mut folder) = (Server::new(0), Folder::default());

    // Rendered: the song kept, its sound, its piano roll, and what it takes as a file.
    let rendered = call(&mut server, &mut folder, "render_song", &format!(r#"{{"song":{PATTERNS}}}"#));
    assert!(!rendered.refused, "{}", rendered.text);
    assert_eq!((files(&folder, ".sidsong").len(), files(&folder, ".wav").len(), files(&folder, ".png").len()), (1, 1, 1));
    assert!(files(&folder, ".json").is_empty(), "a song is kept as one file, a .sidsong");
    assert!(rendered.text.contains("As a .sid file"), "{}", rendered.text);
    assert!(rendered.text.contains("file:///the%20folder/"), "a file is answered with its URI: {}", rendered.text);
    assert_eq!(rendered.of("resource_link").len(), 2);
    let song = files(&folder, ".sidsong").remove(0);

    // Written: a song with patterns is the song written out, byte for byte.
    let first = call(&mut server, &mut folder, "write_sid", &format!(r#"{{"file":"{song}"}}"#));
    assert!(!first.refused && first.text.contains("Checked"), "{}", first.text);
    let second = call(&mut server, &mut folder, "write_sid", &format!(r#"{{"song":{WRITTEN_OUT}}}"#));
    assert!(!second.refused, "{}", second.text);
    let sids = files(&folder, ".sid");
    assert_eq!(sids.len(), 2);
    assert!(folder.0[&sids[0]].starts_with(b"PSID"));
    assert_eq!(folder.0[&sids[0]], folder.0[&sids[1]], "patterns and the notes written out are one song");

    // Changed: a pattern's note, kept under a new name, and another file for it.
    let songs = files(&folder, ".sidsong").len();
    let changed = call(&mut server, &mut folder, "write_sid", &format!(r#"{{"file":"{song}","changes":[{{"at":"patterns/bass a/notes/2","to":[2,0.5,40]}}]}}"#));
    assert!(!changed.refused, "{}", changed.text);
    assert_eq!(files(&folder, ".sidsong").len(), songs + 1);
    let sids = files(&folder, ".sid");
    assert_ne!(folder.0[&sids[0]], folder.0[&sids[2]]);
    // A change that cannot be made keeps nothing.
    let count = folder.0.len();
    let wrong = call(&mut server, &mut folder, "write_sid", &format!(r#"{{"file":"{song}","changes":[{{"at":"tracks/nobody/notes","to":[]}}]}}"#));
    assert!(wrong.refused);
    assert_eq!(folder.0.len(), count);

    // A part of it: a stretch, and a track alone.
    let part = call(&mut server, &mut folder, "render_song", &format!(r#"{{"file":"{song}","from":2,"seconds":1,"only":["bass"]}}"#));
    assert!(!part.refused, "{}", part.text);
    let snippet = files(&folder, ".wav").pop().unwrap();
    assert_eq!(folder.0[&snippet].len(), 44 + 44100 * 4);
    assert!(call(&mut server, &mut folder, "render_song", &format!(r#"{{"file":"{song}","only":["nobody"]}}"#)).refused);

    // Shown: a stretch of the song on the chip, with the writes themselves.
    let stretch = call(&mut server, &mut folder, "play_registers", &format!(r#"{{"file":"{song}","at":1,"seconds":0.1}}"#));
    assert!(!stretch.refused && stretch.text.contains("$D4") && stretch.text.contains("call 0"), "{}", stretch.text);
    assert!(call(&mut server, &mut folder, "play_registers", &format!(r#"{{"file":"{song}","at":9999}}"#)).refused);

    // As a file: the one it is kept as, with nothing more written, which reads back as
    // text and has the song as it was written inside.
    let count = folder.0.len();
    let kept = call(&mut server, &mut folder, "write_sidsong", &format!(r#"{{"file":"{song}"}}"#));
    assert!(!kept.refused && kept.text.contains(&song), "{}", kept.text);
    assert_eq!(folder.0.len(), count);
    let read = call(&mut server, &mut folder, "read_file", &format!(r#"{{"name":"{song}"}}"#));
    assert!(!read.refused && read.text.contains("\"sidsong\"") && read.text.contains("\"bass a\""));
    // A file of the older kind, the song alone, is read and kept as a .sidsong.
    folder.0.insert("undead-sid-900.json".to_string(), PATTERNS.as_bytes().to_vec());
    let old = call(&mut server, &mut folder, "write_sid", r#"{"file":"undead-sid-900.json"}"#);
    assert!(!old.refused && old.text.contains(".sidsong"), "{}", old.text);
    assert_eq!(folder.0[&files(&folder, ".sid").pop().unwrap()], folder.0[&sids[0]]);
}

/// A song is one file, a .sidsong, whatever plays its tracks: written for any song, and
/// played again from the file.
#[test]
fn any_song_is_a_sidsong_file_and_is_played_from_it() {
    let (mut server, mut folder) = (Server::new(0), Folder::default());
    let loud = |sound: &[u8]| sound[44..].chunks(2).any(|sample| i16::from_le_bytes([sample[0], sample[1]]).abs() > 500);

    // A chip's voice and a track of grains: both are in the file, the track with its
    // settings by their IDs, and the chip with its level and place.
    let written = call(&mut server, &mut folder, "write_sidsong", &format!(r#"{{"song":{GRAINS}}}"#));
    assert!(!written.refused && written.text.contains("cloud"), "{}", written.text);
    let sidsong = files(&folder, ".sidsong").remove(0);
    let file = json::parse_bytes(&folder.0[&sidsong]).expect("a .sidsong file is JSON");
    let track = &file.get("tracks").and_then(Value::as_array).expect("tracks")[0];
    assert_eq!(track.get("instrument").and_then(Value::as_str), Some("undead-sid-synth"));
    assert_eq!((track.get("level").and_then(Value::as_i64), track.get("pan").and_then(Value::as_i64)), (Some(90), Some(30)));
    let settings = track.get("sound").and_then(|sound| sound.get("settings")).expect("settings");
    assert_eq!((settings.get("40").and_then(Value::as_i64), settings.get("42").and_then(Value::as_i64)), (Some(1), Some(12)));
    assert_eq!(track.get("notes").and_then(Value::as_array).map(|notes| notes.len()), Some(3));
    let mix = &file.get("mix").and_then(Value::as_array).expect("mix")[0];
    assert_eq!((mix.get("level").and_then(Value::as_i64), mix.get("pan").and_then(Value::as_i64)), (Some(80), Some(-20)));
    assert!(file.get("tempo").is_some() && file.get("notes").is_some());

    // Played from the file: the same length as from the song as it was written, to a
    // call, and with sound in it.
    let from_song = call(&mut server, &mut folder, "render_song", &format!(r#"{{"song":{GRAINS}}}"#));
    let from_file = call(&mut server, &mut folder, "render_song", &format!(r#"{{"file":"{sidsong}"}}"#));
    assert!(!from_song.refused && !from_file.refused, "{}\n{}", from_song.text, from_file.text);
    let sounds = files(&folder, ".wav");
    let (a, b) = (&folder.0[&sounds[0]], &folder.0[&sounds[1]]);
    assert!(a.len().abs_diff(b.len()) <= 4 * 44100 / 25, "{} and {} bytes", a.len(), b.len());
    assert!(loud(a) && loud(b));
    assert!(from_file.text.contains("cloud"), "the track is named: {}", from_file.text);

    // As a .sid file: the chip's part, said so, and the same file from either.
    let one = call(&mut server, &mut folder, "write_sid", &format!(r#"{{"song":{GRAINS}}}"#));
    let two = call(&mut server, &mut folder, "write_sid", &format!(r#"{{"file":"{sidsong}"}}"#));
    assert!(!one.refused && one.text.contains("ONLY THE CHIP'S PART") && one.text.contains("cloud"), "{}", one.text);
    assert!(!two.refused && two.text.contains("ONLY THE CHIP'S PART"), "{}", two.text);
    let sids = files(&folder, ".sid");
    assert_eq!(folder.0[&sids[0]], folder.0[&sids[1]]);
    // A stretch of it on the chip.
    assert!(!call(&mut server, &mut folder, "play_registers", &format!(r#"{{"file":"{sidsong}","at":0.5,"seconds":0.1}}"#)).refused);
    // A stretch of the synth's track alone: played from shortly before it, not from the
    // beginning, and it sounds and is as long as asked.
    let stretch = call(&mut server, &mut folder, "render_song", &format!(r#"{{"file":"{sidsong}","only":["cloud"],"from":1,"seconds":1}}"#));
    assert!(!stretch.refused, "{}", stretch.text);
    let cut = &folder.0[&files(&folder, ".wav").pop().unwrap()];
    assert!(loud(cut) && cut.len().abs_diff(44 + 44100 * 4) <= 8, "{} bytes", cut.len());
    // Played a second time, the song comes from what the server kept, and is the same
    // file; so is a stretch cut from it.
    let b = folder.0[&sounds[1]].clone();
    let again = call(&mut server, &mut folder, "render_song", &format!(r#"{{"file":"{sidsong}"}}"#));
    assert!(!again.refused, "{}", again.text);
    assert!(folder.0[&files(&folder, ".wav").pop().unwrap()] == b, "the second playing is another file");
    let within = call(&mut server, &mut folder, "render_song", &format!(r#"{{"file":"{sidsong}","from":1,"seconds":1}}"#));
    assert!(!within.refused, "{}", within.text);
    assert!(folder.0[&files(&folder, ".wav").pop().unwrap()][44..] == b[44 + 44100 * 4..44 + 44100 * 8], "the stretch is not the song's");
    // A change goes on from the file, since the song as it was written is in it.
    let changed = call(&mut server, &mut folder, "write_sidsong", &format!(r#"{{"file":"{sidsong}","changes":[{{"at":"sounds/cloud/settings/Grain Density","to":30}}]}}"#));
    assert!(!changed.refused, "{}", changed.text);
    let after = String::from_utf8(folder.0[&files(&folder, ".sidsong").pop().unwrap()].clone()).unwrap();
    assert!(after.contains("\"42\": 30") && after.contains("\"Grain Density\": 30"), "{after}");
    // A file whose notes were changed elsewhere is no longer that song: it is played
    // as it stands, and a change is refused.
    let other = String::from_utf8(folder.0[&sidsong].clone()).unwrap().replace("\"note\": 57", "\"note\": 58");
    folder.0.insert("other.sidsong".to_string(), other.into_bytes());
    assert!(!call(&mut server, &mut folder, "render_song", r#"{"file":"other.sidsong"}"#).refused);
    let refused = call(&mut server, &mut folder, "render_song", r#"{"file":"other.sidsong","changes":[{"at":"title","to":"x"}]}"#);
    assert!(refused.refused && refused.text.contains("played as it is"), "{}", refused.text);

    // As a project for a DAW: a track for the chip's part and one for the grains, each
    // with the plugin's state, and what a project has not is said.
    let reaper = call(&mut server, &mut folder, "write_project", &format!(r#"{{"file":"{sidsong}","daw":"reaper"}}"#));
    assert!(!reaper.refused && reaper.text.contains("01 bass, 02 cloud") && reaper.text.contains("NOT IN THE PROJECT"), "{}", reaper.text);
    let project = String::from_utf8(folder.0[&files(&folder, ".rpp").remove(0)].clone()).unwrap();
    assert!(project.starts_with("<REAPER_PROJECT") && project.matches("<TRACK").count() == 2 && project.matches("<SOURCE MIDI").count() == 2, "{project}");
    assert!(project.contains("NAME \"02 cloud\"") && project.contains("TEMPO 120"));
    let live = call(&mut server, &mut folder, "write_project", &format!(r#"{{"file":"{sidsong}","daw":"live"}}"#));
    assert!(!live.refused, "{}", live.text);
    assert!(folder.0[&files(&folder, ".als").remove(0)].starts_with(&[0x1F, 0x8B]), "a Live set is packed with gzip");
    assert!(call(&mut server, &mut folder, "write_project", &format!(r#"{{"file":"{sidsong}","daw":"cubase"}}"#)).refused);

    // A project's file is answered by its place, not its bytes.
    let rpp = files(&folder, ".rpp").remove(0);
    let place = call(&mut server, &mut folder, "read_file", &format!(r#"{{"name":"{rpp}"}}"#));
    assert!(!place.refused && place.of("resource_link").len() == 1 && place.of("resource").is_empty(), "{}", place.text);

    // A song that no .sidsong file holds is played all the same, and said not to be kept.
    let songs = files(&folder, ".sidsong").len();
    let four = call(&mut server, &mut folder, "render_song", &format!(r#"{{"song":{FOUR_CHIPS}}}"#));
    assert!(!four.refused && four.text.contains("NOT KEPT"), "{}", four.text);
    assert_eq!(files(&folder, ".sidsong").len(), songs);
    assert!(call(&mut server, &mut folder, "write_sidsong", &format!(r#"{{"song":{FOUR_CHIPS}}}"#)).refused);

    // Grains alone: a file all the same, played from it, and no .sid file.
    let alone = call(&mut server, &mut folder, "write_sidsong", &format!(r#"{{"song":{GRAINS_ALONE}}}"#));
    assert!(!alone.refused, "{}", alone.text);
    let sidsong = files(&folder, ".sidsong").pop().unwrap();
    let text = String::from_utf8(folder.0[&sidsong].clone()).unwrap();
    // The whole file given as the song.
    let played = call(&mut server, &mut folder, "render_song", &format!(r#"{{"song":{text}}}"#));
    assert!(!played.refused, "{}", played.text);
    assert!(loud(&folder.0[&files(&folder, ".wav").pop().unwrap()]));
    let none = call(&mut server, &mut folder, "write_sid", &format!(r#"{{"file":"{sidsong}"}}"#));
    assert!(none.refused && none.text.contains("write_sidsong"), "{}", none.text);
}

#[test]
fn files_are_read_by_name_and_a_long_sound_is_its_link() {
    let (mut server, mut folder) = (Server::new(0), Folder::default());
    assert!(!call(&mut server, &mut folder, "render_song", &format!(r#"{{"song":{PATTERNS}}}"#)).refused);
    let (wav, png) = (files(&folder, ".wav").remove(0), files(&folder, ".png").remove(0));

    let list = call(&mut server, &mut folder, "read_file", "{}");
    assert!(list.text.contains(&wav) && list.text.contains(&png));

    let picture = call(&mut server, &mut folder, "read_file", &format!(r#"{{"name":"{png}"}}"#));
    assert_eq!(picture.of("image").len(), 1);

    // The whole song's sound is too large to send: its link, and no data.
    let whole = folder.0[&wav].len();
    assert!(whole > 1 << 20);
    let sound = call(&mut server, &mut folder, "read_file", &format!(r#"{{"name":"{wav}"}}"#));
    assert!(!sound.refused && sound.of("resource_link").len() == 1 && sound.of("resource").is_empty() && sound.of("audio").is_empty());
    assert!(sound.text.contains("fallback"));
    // The reduced copy, said to be one: a quarter of the bytes.
    let reduced = call(&mut server, &mut folder, "read_file", &format!(r#"{{"name":"{wav}","compact":true}}"#));
    assert!(reduced.text.contains("reduced copy") && reduced.text.contains("fallback"));
    let blob = reduced.of("resource")[0].get("resource").and_then(|resource| resource.get("blob")).and_then(Value::as_str).expect("the copy's bytes").len();
    let bytes = blob / 4 * 3;
    assert!(bytes.abs_diff(whole / 4) < 64, "{bytes} of {whole}");

    // A name and never a path.
    for name in ["../secret.json", "/etc/passwd", "a/b.json", ".hidden.json"] {
        assert!(call(&mut server, &mut folder, "read_file", &format!(r#"{{"name":"{name}"}}"#)).refused, "{name}");
    }
    assert!(call(&mut server, &mut folder, "read_file", r#"{"name":"undead-sid-999.wav"}"#).refused);
}

#[test]
fn a_server_counts_on_from_the_files_that_are_there() {
    let (mut server, mut folder) = (Server::new(41), Folder::default());
    assert!(!call(&mut server, &mut folder, "render", r#"{"patch":"SOLO SAW","notes":[{"note":57,"start":0,"length":0.2}]}"#).refused);
    assert_eq!(files(&folder, ".wav"), ["undead-sid-042.wav"]);
    assert_eq!(sid_mcp::number_of("undead-sid-042.wav"), Some(42));
    assert_eq!(sid_mcp::number_of("agent.json"), None);
}
