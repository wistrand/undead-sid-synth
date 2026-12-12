# Installing UndeadSID

UndeadSID is a VST3 instrument. There is no installer: copy one folder and rescan.

Always copy the whole `UndeadSID.vst3` folder, never only the file inside it.

This is an early test build, tested only in REAPER on Linux.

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

The build is not notarized by Apple. If macOS blocks it, open System Settings > Privacy &
Security, find the message about UndeadSID and choose "Open Anyway" (or "Allow Anyway"),
then rescan in the DAW.

## Linux x64

1. Unpack `UndeadSID-Linux-x64.tar.gz`.
2. Copy `UndeadSID.vst3` to `~/.vst3/`. Create the folder if it does not exist.
3. Start your DAW and rescan plugins.

## Check that it works

Add UndeadSID to an instrument track and play a note. You should hear a pulse-wave tone at
the pitch you play, with up to three notes at once.

## Removing

Delete the `UndeadSID.vst3` folder from the location above.

## Verifying the download

Each archive has a `.sha256` file next to it on the download page. Compare it with
`sha256sum` (Linux), `shasum -a 256` (macOS) or `Get-FileHash` (Windows PowerShell).
