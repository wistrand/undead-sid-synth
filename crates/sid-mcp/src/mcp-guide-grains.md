# The instrument as grains

With Grains on, a key does not play the chip directly. One note of the patch (C4, four
seconds) is captured, and each key then plays short pieces of that note, many at a time
and overlapping. A piece is a whole chip replaying that part of the note, so pitch is
changed without changing speed.

- Grain Length: how long one piece is. Short pieces blur into a texture, long ones keep
  the note's own movement.
- Grain Density: how many start each second, for each held key.
- Grain Place: where in the captured note the pieces are taken from. Early is the attack,
  late is the tail.
- Grain Scatter: how far from Place a piece may start, at random.
- Grain Scan: Place moves through the note at this speed while the key is held.
- Grain Attack: how softly each piece fades in.
- Grain Detune: each piece is tuned a little apart.
- Grain One Shot: with Scan above 0, the key walks through the note once and stops. With
  Scan at 0 the key is a stroke: Density pieces at once, Scatter spreading them in time
  like a strum, each ringing from Place to the note's end. Plucked and struck sounds.

At most 24 pieces sound at once in a track, over all its held keys. Count before you set
it: Density times Length in seconds is how many overlap for one key, and that times the
keys held together is what the track asks for. Density 12 with Length 750 is 9 for a key
and 36 for a four-note chord. When a chord asks for more than about 19, every key starts
fewer pieces, by the same share, so the Density you wrote is not the one you hear: that
chord plays as Density 6.4. Density 6 gives 18 and plays as written. Keep it well under
24 where you can: each piece is a chip, so a track at 24 takes as long to play as eight
songs' worth of chips, and one at 8 a third of that. A pad seldom needs more than 3 to 5
for a key. The setting Chip Spread places each piece at its own spot between left and right.

The factory patches whose names start with GRAIN are worked examples: read one with
`get_patch` before making your own. A patch with a slow attack and a long release makes
a better capture than a short blip, since the pieces need something to be taken from.
