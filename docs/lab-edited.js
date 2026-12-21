// The one function the lab page and its audio thread share (lab.js, lab-worklet.js): what a
// register holds once the page's held registers, pitch and transpositions are applied.
// A register's value as the chip gets it, from what the tune wrote ('shadow', below 0 where
// nothing was written yet) and the changes the page asks for: the voices' frequencies times
// 'ratio' and times the voice's own in 'by' (an instrument's transposition), then bits held
// ('keep' clears them, 'set' gives them).
export function edited(shadow, register, edit, by) {
  const told = (r) => shadow[r] < 0 ? 0 : shadow[r];
  let value = told(register);
  const ratio = register < 21 ? edit.ratio * (by ? by[Math.floor(register / 7)] : 1) : 1;
  if (register < 21 && register % 7 < 2 && ratio !== 1) {
    const low = register - register % 7;
    const frequency = Math.min(65535, Math.round((told(low) | told(low + 1) << 8) * ratio));
    value = register % 7 ? frequency >> 8 : frequency & 255;
  }
  return value & edit.keep[register] | edit.set[register];
}
