# Installing UndeadSID

UndeadSID is a VST3 instrument. There is no installer: copy one folder and rescan.

Always copy the whole `UndeadSID.vst3` folder, never only the file inside it.

This build has been played in REAPER on Linux and in Ableton Live on macOS. The Windows
build has never been run.

## Windows x64

1. Unzip `UndeadSID-Windows-x64.zip`.
2. Copy `UndeadSID.vst3` to `C:\Program Files\Common Files\VST3\`. Windows may ask for
   administrator approval.
3. Start your DAW and rescan plugins.

## macOS (Intel and Apple Silicon)

1. Unzip `UndeadSID-macOS-universal.zip`.
2. Copy `UndeadSID.vst3` to `~/Library/Audio/Plug-Ins/VST3/`. In Finder, choose
   Go > Go to Folder and paste that path.
3. Start your DAW and rescan plugins.

The build is not notarized by Apple, so macOS blocks it after a download ("Apple could not
verify..."). Open Terminal and remove the download mark from the plugin:

```
xattr -dr com.apple.quarantine ~/Library/Audio/Plug-Ins/VST3/UndeadSID.vst3
```

This tells macOS to skip its check for this one plugin. Only do it for a copy you
downloaded from this project's page and whose checksum you compared (see below).

The other way is System Settings > Privacy & Security, the message about UndeadSID and
"Open Anyway". That button did nothing in the one test so far (Ableton Live 12 on
macOS 26).

Then rescan. A DAW that already saw the blocked plugin may skip it on a normal rescan. In
Ableton Live, hold Option while you click Rescan in Settings > Plug-Ins, and check that
"Use VST3 Plug-In System Folders" is on there.

## Linux x64

1. Unpack `UndeadSID-Linux-x64.tar.gz`.
2. Copy `UndeadSID.vst3` to `~/.vst3/`. Create the folder if it does not exist.
3. Start your DAW and rescan plugins.

## Check that it works

Add UndeadSID to an instrument track and hold a note. It opens with the patch ARP MINOR,
so you should hear a fast minor arpeggio built on the note you hold. The arrows at the
bottom of the panel step to the other patches; INIT is a plain pulse tone.

Every control is explained at https://undead-sid.org/reference.html

## Tunes you drop on the panel

UndeadSID includes no tunes and no patches made from tunes. When you drop a `.sid` file on
the panel, the patches it adds are derived from that tune: knob settings fitted to its
instruments, and a short register program that plays each one as the tune did. The same
goes for a `.sidpatch` patch bank made from a tune, which the panel also takes.

PLAY plays the tune itself, so you can hear which one you have. If the file holds several
tunes, the arrows at the right of the PROGRAM switch step through them, and the number
between them says which one the patches are from. PLAY stops when you close the window.

While a dropped tune is on the panel, an EXPORT button is next to the PROGRAM switch. It
writes `NAME-export.zip` to the folder `UndeadSID` in your Documents: the notes of the tune
chosen as a MIDI file, the instruments, a REAPER project and an Ableton Live set. The small
button at the right of the title sets how much of the tune it takes: 1, 3 or 5 minutes
from the start. That archive is derived from the tune too.

The instrument you have loaded is saved with your DAW project. The tune and its other
instruments are not, so drop the file again to get them back. The knob settings are saved
like any others, with the instrument's name and the tune's title. The register program is
saved while the PROGRAM switch is on; a dropped tune's patches start with it off, playing as
knob settings. The panel says so while such a patch is loaded.

If the tune is someone else's work, a project or preset you share carries data derived from
that work. Whether you may share it is between you and the tune's rights holder; this note
is not legal advice. Your own tunes, and patches you set by hand, carry no such question.

## Removing

Delete the `UndeadSID.vst3` folder from the location above.

## Verifying the download

Each archive has a `.sha256` file next to it on the download page. Compare it with
`sha256sum` (Linux), `shasum -a 256` (macOS) or `Get-FileHash` (Windows PowerShell).
