//! A deflate packer small enough to own: one block with the fixed Huffman codes of
//! RFC 1951 and matches found through a hash of three bytes. No external crate. Made for
//! the Live set in an export, which is XML that repeats itself and packs to a fraction;
//! a general packer with its own code tables would do better on other data.

/// How far back a match may lie, and how long it may be: the format's limits.
const WINDOW: usize = 32_768;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
/// Earlier places with the same three bytes that are tried for the longest match.
const CHAIN: usize = 48;
const HASH_SIZE: usize = 1 << 15;
const NONE: u32 = u32::MAX;

const LENGTH_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LENGTH_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DISTANCE_BASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DISTANCE_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// Bits into bytes, the first bit in the lowest place.
struct Bits {
    out: Vec<u8>,
    hold: u32,
    count: u32,
}

impl Bits {
    /// `bits` bits of `value`, lowest first: at most 16.
    fn put(&mut self, value: u32, bits: u32) {
        self.hold |= value << self.count;
        self.count += bits;
        while self.count >= 8 {
            self.out.push(self.hold as u8);
            self.hold >>= 8;
            self.count -= 8;
        }
    }

    /// A Huffman code, which goes highest bit first.
    fn code(&mut self, code: u32, bits: u32) {
        self.put(code.reverse_bits() >> (32 - bits), bits);
    }

    /// A literal byte, the end of the block (256) or a length code, in the fixed codes.
    fn symbol(&mut self, symbol: u32) {
        match symbol {
            0..=143 => self.code(0x30 + symbol, 8),
            144..=255 => self.code(0x190 + symbol - 144, 9),
            256..=279 => self.code(symbol - 256, 7),
            _ => self.code(0xC0 + symbol - 280, 8),
        }
    }

    fn matched(&mut self, length: usize, distance: usize) {
        let at = LENGTH_BASE.partition_point(|base| *base as usize <= length) - 1;
        self.symbol(257 + at as u32);
        self.put((length - LENGTH_BASE[at] as usize) as u32, LENGTH_EXTRA[at] as u32);
        let at = DISTANCE_BASE.partition_point(|base| *base as usize <= distance) - 1;
        self.code(at as u32, 5);
        self.put((distance - DISTANCE_BASE[at] as usize) as u32, DISTANCE_EXTRA[at] as u32);
    }
}

/// `bytes` as a deflate stream of one block.
pub fn deflate(bytes: &[u8]) -> Vec<u8> {
    let mut bits = Bits { out: Vec::with_capacity(bytes.len() / 4 + 16), hold: 0, count: 0 };
    // The last block, with the fixed codes.
    bits.put(1, 1);
    bits.put(1, 2);
    // The newest place each hash was seen at, and for each place (within the window)
    // the one before it with the same hash.
    let mut head = vec![NONE; HASH_SIZE];
    let mut before = vec![NONE; WINDOW];
    let hash = |at: usize| ((bytes[at] as usize) << 10 ^ (bytes[at + 1] as usize) << 5 ^ bytes[at + 2] as usize) & (HASH_SIZE - 1);
    let mut at = 0;
    while at < bytes.len() {
        let (mut length, mut distance) = (0, 0);
        if at + MIN_MATCH <= bytes.len() {
            let slot = hash(at);
            let most = (bytes.len() - at).min(MAX_MATCH);
            let mut candidate = head[slot];
            for _ in 0..CHAIN {
                // A place too far back ends the chain: those before it are further still,
                // or the window's memory of them has been written over.
                if candidate == NONE || candidate as usize >= at || at - candidate as usize > WINDOW {
                    break;
                }
                let from = candidate as usize;
                let same = bytes[from..].iter().zip(&bytes[at..at + most]).take_while(|(a, b)| a == b).count();
                if same > length {
                    (length, distance) = (same, at - from);
                    if same == most {
                        break;
                    }
                }
                candidate = before[from & (WINDOW - 1)];
            }
            before[at & (WINDOW - 1)] = head[slot];
            head[slot] = at as u32;
        }
        if length < MIN_MATCH {
            bits.symbol(bytes[at] as u32);
            at += 1;
            continue;
        }
        bits.matched(length, distance);
        // The places inside the match can start later matches too.
        for inside in at + 1..at + length {
            if inside + MIN_MATCH <= bytes.len() {
                let slot = hash(inside);
                before[inside & (WINDOW - 1)] = head[slot];
                head[slot] = inside as u32;
            }
        }
        at += length;
    }
    bits.symbol(256);
    if bits.count > 0 {
        bits.out.push(bits.hold as u8);
    }
    bits.out
}

/// A gzip file of `bytes`: no name, no time.
pub fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 0xFF];
    out.extend(deflate(bytes));
    out.extend(crate::zip::crc32(bytes).to_le_bytes());
    out.extend((bytes.len() as u32).to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unpacks one block with the fixed codes: enough to read back what [deflate] writes.
    fn inflate(packed: &[u8]) -> Option<Vec<u8>> {
        let mut place = 0usize;
        let mut bit = |count: u32| -> Option<u32> {
            let mut value = 0;
            for index in 0..count {
                value |= ((*packed.get(place / 8)? >> (place % 8)) as u32 & 1) << index;
                place += 1;
            }
            Some(value)
        };
        if bit(3)? != 0b011 {
            return None;
        }
        let mut out = Vec::new();
        loop {
            // Codes come highest bit first: seven bits, then one or two more.
            let mut code = 0;
            for _ in 0..7 {
                code = code << 1 | bit(1)?;
            }
            let symbol = if code <= 0x17 {
                256 + code
            } else {
                code = code << 1 | bit(1)?;
                match code {
                    0x30..=0xBF => code - 0x30,
                    0xC0..=0xC7 => 280 + code - 0xC0,
                    _ => {
                        code = code << 1 | bit(1)?;
                        144 + code.checked_sub(0x190)?
                    }
                }
            };
            match symbol {
                0..=255 => out.push(symbol as u8),
                256 => return Some(out),
                _ => {
                    let at = symbol as usize - 257;
                    let length = *LENGTH_BASE.get(at)? as usize + bit(LENGTH_EXTRA[at] as u32)? as usize;
                    let mut code = 0;
                    for _ in 0..5 {
                        code = code << 1 | bit(1)?;
                    }
                    let distance = *DISTANCE_BASE.get(code as usize)? as usize + bit(DISTANCE_EXTRA[code as usize] as u32)? as usize;
                    let from = out.len().checked_sub(distance)?;
                    for index in 0..length {
                        out.push(out[from + index]);
                    }
                }
            }
        }
    }

    /// Bytes with no pattern, from a fixed seed.
    fn noise(count: usize) -> Vec<u8> {
        let mut state = 0x2545_F491u32;
        (0..count)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state >> 11) as u8
            })
            .collect()
    }

    #[test]
    fn what_goes_in_comes_out() {
        let mut xml = Vec::new();
        for track in 0..300 {
            xml.extend(format!("<Track Id=\"{track}\"><Name Value=\"lead {}\" /><Volume Value=\"0.{}\" /></Track>\n", track % 7, track * 37 % 1000).bytes());
        }
        // Past the window, so matches across it are tried and refused.
        let mut far = noise(40_000);
        far.extend(noise(40_000));
        let cases: [&[u8]; 8] = [b"", b"a", b"ab", b"abc", b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", &vec![0u8; 100_000], &xml, &far];
        for case in cases {
            let packed = deflate(case);
            assert_eq!(inflate(&packed).as_deref(), Some(case), "{} bytes", case.len());
        }
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(inflate(&deflate(&all)), Some(all));
    }

    #[test]
    fn what_repeats_packs_small() {
        let mut xml = Vec::new();
        for track in 0..300 {
            xml.extend(format!("<Track Id=\"{track}\"><Name Value=\"lead\" /><Volume Value=\"0.5\" /></Track>\n").bytes());
        }
        assert!(deflate(&xml).len() * 8 < xml.len(), "{} of {}", deflate(&xml).len(), xml.len());
        // 388 matches of 258 bytes, 13 bits each.
        assert!(deflate(&vec![0u8; 100_000]).len() < 640);
        // What does not repeat grows by an eighth at most: nine bits for a high byte.
        let random = noise(50_000);
        assert!(deflate(&random).len() <= random.len() * 9 / 8 + 8);
    }

    #[test]
    fn a_gzip_file_has_its_header_and_its_check() {
        let packed = gzip(b"hello hello hello hello");
        assert_eq!(&packed[..10], [0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 0xFF]);
        let end = packed.len() - 8;
        assert_eq!(inflate(&packed[10..end]).as_deref(), Some(&b"hello hello hello hello"[..]));
        assert_eq!(&packed[end..end + 4], crate::zip::crc32(b"hello hello hello hello").to_le_bytes());
        assert_eq!(&packed[end + 4..], 23u32.to_le_bytes());
    }
}
