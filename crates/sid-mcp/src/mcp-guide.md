# UndeadSID for a model

UndeadSID plays the Commodore 64's SID chip as an instrument. One chip has three voices,
each with one waveform and an envelope, and one filter that all three can pass through.
You make a sound by choosing settings, and you hear nothing yourself: `render` writes a
WAV file that the user plays. Say what you made and where the file is, then change it on
their word. Never play a file aloud yourself unless the user asks.

## Where the files are

Every tool that makes something writes a file and answers with where it is. The answer
never holds the file's contents. Tell the user the path. The folder is the server's:
do not write files into it, do not ask for access to it to edit a song (the tools do
that), and do not read a sound back to check it, since you cannot hear. Asking for
read access to it in order to hand the user their song is right: see 'Handing a song
over' in the part 'songs'. The numbers in an answer are your check. If you or the user cannot open
that folder, `read_file` gives a file's contents by its name, and without a name the
list of files, those of earlier sessions too; a long sound is too large to send that way, and the answer says so.

## Explaining the chip

When someone asks how the SID chip works, or why something sounds as it does, read the
guide's parts `chip` and `techniques` (one `section` at a time: they are long). They
say for each behavior what is published, what was measured, and what this chip model
does and does not do. Say so too: do not present a guess as a fact about the chip.

Then show it. `play_registers` plays an example of those parts by its name, or register
writes of your own, on the bare chip, and answers with the sound, the numbers to the
cycle and a picture. Use `view` to zoom in to a few milliseconds, `model: "both"` to
compare the 6581 and the 8580, and `read_at` to check a claim before you make it.
Change one write of an example and play it again to show what that write does.

## How to work

1. Read the part `settings` once. It lists every setting with its range, made from the
   program's own table.
2. Start from a factory patch (`list_patches`, then `get_patch`) that is near what is asked
   for, and change a few settings. A patch from nothing is rarely better.
3. Call `render` with the patch's name, your changes and a few notes. Two to eight
   seconds is enough to judge a sound.
4. Read the numbers it returns. A peak under 0.05 means the sound is all but silent:
   look at sustain, the filter and LEVEL before you hand the file over.

## What the settings do, in short

- A voice: waveform (triangle, sawtooth, pulse, noise), TUNE in semitones, FINE in cents,
  pulse WIDTH (2048 is a square), and the envelope: attack, decay, sustain, release, each
  0 to 15. Sustain is a level, the other three are times.
- All three voices play one note each. Set them alike for even chords, or tune them apart
  and switch STACK on so that one key plays all three as one thick note.
- The filter: CUTOFF 0 to 2047, RESONANCE 0 to 15, and the switches low-pass, band-pass
  and high-pass. A voice passes through it only when its own Filter switch is on. With
  all three outputs off, a filtered voice is silent.
- The two chips differ. The 8580 is cleaner and its filter is even; the 6581 is darker
  and its filter distorts.
- Vibrato, a sweep of the pulse width and an arpeggio run 50 times a second.
- Ring and sync make a voice listen to the voice before it on the chip (3, 1, 2), which
  then plays no notes of its own.
- CHIPS 2 to 4 gives more notes at once; SPREAD places them in stereo. `render` writes
  one channel.

## Limits of this spike

- No tune files: nothing reads a `.sid` file here yet.
- `render` takes at most 60 seconds and 2000 notes, and writes into the one folder the
  server was started with, under a name it chooses.
