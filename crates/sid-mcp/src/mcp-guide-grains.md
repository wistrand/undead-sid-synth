# The instrument as grains

With Grains on, a key does not play the chip directly. One note of the patch (C4, four
seconds) is captured, and each key then plays short pieces of that note, many at a time
and overlapping. A piece is a whole chip replaying that part of the note, so pitch is
changed without changing speed.

- Grain Length: how long one piece is. Short pieces blur into a texture, long ones keep
  the note's own movement.
- Grain Density: how many start each second. At most 24 sound at once.
- Grain Place: where in the captured note the pieces are taken from. Early is the attack,
  late is the tail.
- Grain Scatter: how far from Place a piece may start, at random.
- Grain Scan: Place moves through the note at this speed while the key is held.
- Grain Attack: how softly each piece fades in.
- Grain Detune: each piece is tuned a little apart.
- Grain One Shot: with Scan above 0, the key walks through the note once and stops. With
  Scan at 0 the key is a stroke: Density pieces at once, Scatter spreading them in time
  like a strum, each ringing from Place to the note's end. Plucked and struck sounds.

The factory patches whose names start with GRAIN are worked examples: read one with
`get_patch` before making your own. A patch with a slow attack and a long release makes
a better capture than a short blip, since the pieces need something to be taken from.
