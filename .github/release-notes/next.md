- The lab has a third demo tune, Neon Drift.
- The lab opens a song in the .sidsong format, with the song's own notes and instruments, and plays the tracks such a song gives to the whole synth.
- Two waveforms chosen together, as many tune instruments do, sound as on the chips they were measured on, and differently on the 6581 and the 8580: pulse with triangle, and sawtooth with triangle, which is now much quieter. On the 8580, noise chosen together with pulse falls silent, as on the chip.
- A new instance opens with the patch ARP MINOR, not INIT. Saved projects are unchanged.
- A voice left with no waveform keeps the level it had, as recordings of both chips show. It fell to silence within a millisecond before, which some tunes turned into a thump.
- A tune that reads the processor's port at $00 and $01 finds what a C64 has there.
- The 6581 sounds different, fitted again to recordings: a note carries its envelope as a level of its own, so a sudden attack or a cut release thumps as on the chip, and it is somewhat louder.
- Ring modulation turns the triangle over in the other half of the source's cycle, on both chips. With sync from the same source that is another sound.
- The filter's low-pass and high-pass turn the sound over, as on the chips. A patch with one voice through the filter and another past it sounds different where the two overlap.
- A patch change, or a filter switch, no longer thumps. On the 6581 it could reach full scale with no key held.
- Grains through the shared filter no longer rumble and take up headroom when the patch sends its voices through the filter.
- WIDE spreads grains over left and right, each at a place of its own. Grains were in the middle before.
- A chord that asks for more grains than can sound plays fewer for every key, evenly. Before, the ones over were left out as they came.
- The left and right arrow keys step through the patches.
- The lab plays an instrument as grains by the tune's own notes: "From the song" on the Grains card, with the rest of the tune playing beside it. Instruments picked in the list with Ctrl and a click play as grains too, up to four in all.

The Windows build has not been run in a DAW.
