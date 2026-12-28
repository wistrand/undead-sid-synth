Early test build.

- An instrument from a tune keeps more of the tune: an envelope written again during the note, a filter cutoff that moves with each note, and vibrato in the tune's own steps. A project saved with such an instrument plays it as its knobs alone in an older build.
- `.sidpatch` banks are JSON now (version 1 of the format): the export and the lab's Save bank write it, and the panel loads it. Older banks still load. An export made by this build needs this build's plugin.
- The lab's instrument editor and keyboard play and keep the new parts. Edits kept in the browser from before are not used again.
- The lab's timeline no longer stutters on tunes with thousands of instruments (tunes read from sampled sound).
- The lab and an export warn when a tune has too many notes a second to be one played with notes and instruments.
- The panel, the lab and the export open Sidplayer music (`.mus` files), played by rules measured on the Sidplayer program. The lab plays one to its own end. A `.str` file beside it adds its three voices on a second chip; how the two play together is assumed, not measured.
- The lab has a Grains card (experimental): the tune, or the instrument chosen in the list, played as grains, each grain a whole chip that follows the tune's own writes. With "From keys" on, the keyboard plays them; a MIDI keyboard's velocity, pressure and bend shape each note, each finger its own with MPE, where a finger's slide also moves the place its grains are taken from.
- A MIDI keyboard's volume control, or a Push's volume knob, sets the lab's volume.
- No click on the first sample of a 6581 that starts with a filter output on.
- No click when a patch change or the panel switches a filter output, the chip count or the chip model.
- A bounce with GRAINS or a voice knob automated comes out the same every time: rendering offline, the plugin waits for the grains' note.
- FINE in each voice row: the voice's pitch in cents.
- STACK: a key plays the three voice rows together in one chip, and the grains are of that.
- The grains' note is captured again by itself after a voice knob was turned, once no key is held.
- ONCE on the grains page: a key goes through the sound once and dies away, for struck and plucked sounds; with SCAN at 0 a key is one stroke of a few whole grains. A key's velocity sets how loud its grains are.
- A dropped `.sid` file opens at the subsong the file names as its start, not always the first; the standalone's `--sid` and `--export` too.
- A page on granular SID that explains the grains, with the instrument and a melody to try each control on (`grains.html`).
- A host that automates every parameter in the same block no longer has one of them ignored.
- ON beside the GRAINS button switches grains on and off from the first page.
- Choosing a factory patch switches GRAINS on or off as the patch was written.
- Fourteen factory patches written for grains: strings, two cellos, brass and voices, and as strokes a felt and a bright piano, a nylon and a twelve-string guitar, a marimba, a clavinet, an upright bass, a sitar and a music box.
- Grains in the plugin (experimental): the GRAINS button under the name opens a second page, where a switch plays a note as grains of the sound, with seven knobs, seven presets and a picture of the grains, up to 24 at once.

The Windows build has not been run in a DAW.
