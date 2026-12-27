Early test build.

- An instrument from a tune keeps more of the tune: an envelope written again during the note, a filter cutoff that moves with each note, and vibrato in the tune's own steps. A project saved with such an instrument plays it as its knobs alone in an older build.
- `.sidpatch` banks are JSON now (version 1 of the format): the export and the lab's Save bank write it, and the panel loads it. Older banks still load. An export made by this build needs this build's plugin.
- The lab's instrument editor and keyboard play and keep the new parts. Edits kept in the browser from before are not used again.
- The lab's timeline no longer stutters on tunes with thousands of instruments (tunes read from sampled sound).
- The lab and an export warn when a tune has too many notes a second to be one played with notes and instruments.
- The panel, the lab and the export open Sidplayer music (`.mus` files), played by rules measured on the Sidplayer program. The lab plays one to its own end. A `.str` file beside it adds its three voices on a second chip; how the two play together is assumed, not measured.
- The lab has a Grains card (experimental): the tune, or the instrument chosen in the list, played as grains, each grain a whole chip that follows the tune's own writes. With "From keys" on, the keyboard plays them; a MIDI keyboard's velocity, pressure and bend shape each note, each finger its own with MPE, where a finger's slide also moves the place its grains are taken from.
- A MIDI keyboard's volume control, or a Push's volume knob, sets the lab's volume.

The Windows build has not been run in a DAW.
