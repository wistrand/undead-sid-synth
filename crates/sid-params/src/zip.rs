//! A ZIP archive without compression: every file stored as it is.
//!
//! Enough to hand several small files to the user as one, and readable by any unzip
//! program. Written by hand because the format, used this way, is three fixed records
//! and a checksum: a local header before each file's bytes, a central directory entry per
//! file after them all, and an end record. No ZIP64, no encryption, no directories of
//! their own (a name may contain `/`), no timestamps: every entry is dated 1980-01-01, so
//! the same files always give the same bytes.
//!
//! Nothing here touches a file. The caller writes the bytes where it wants them.

/// Why an archive could not be made.
#[derive(Debug, PartialEq, Eq)]
pub enum ZipError {
    /// A name is empty, longer than 255 bytes, not plain ASCII without control characters,
    /// has a character Windows refuses in a file name (`\ : * ? " < > |`), is absolute, or
    /// has a part that is empty, `.` or `..`, or ends in a dot or a space.
    Name(String),
    /// Two files have the same name.
    Duplicate(String),
    /// More than 65,535 files, or a file or the archive too large for 32-bit sizes.
    TooLarge,
}

const LOCAL: u32 = 0x0403_4B50;
const CENTRAL: u32 = 0x0201_4B50;
const END: u32 = 0x0605_4B50;
/// The ZIP version that suffices to read a stored file: 1.0.
const VERSION: u16 = 10;
const METHOD_STORED: u16 = 0;
/// 1980-01-01 00:00:00 in the format's DOS date and time.
const DOS_DATE: u16 = 1 << 5 | 1;
const DOS_TIME: u16 = 0;

const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut index = 0;
    while index < 256 {
        let mut value = index as u32;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 != 0 { 0xEDB8_8320 ^ (value >> 1) } else { value >> 1 };
            bit += 1;
        }
        table[index] = value;
        index += 1;
    }
    table
}

static CRC_TABLE: [u32; 256] = crc_table();

/// The CRC-32 the ZIP format uses (reflected, polynomial 0xEDB88320).
pub fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, byte| CRC_TABLE[((crc ^ *byte as u32) & 0xFF) as usize] ^ (crc >> 8))
}

fn check_name(name: &str) -> Result<(), ZipError> {
    let plain = name.bytes().all(|byte| (0x20..0x7F).contains(&byte) && !b"\\:*?\"<>|".contains(&byte));
    // An archive is opened on other systems than the one that made it.
    let parts_ok = name.split('/').all(|part| !part.is_empty() && part != "." && part != ".." && !part.ends_with(['.', ' ']));
    if name.is_empty() || name.len() > 255 || !plain || !parts_ok {
        return Err(ZipError::Name(name.to_string()));
    }
    Ok(())
}

/// The archive holding `files` (name, content), in that order.
pub fn stored(files: &[(&str, &[u8])]) -> Result<Vec<u8>, ZipError> {
    if files.len() > u16::MAX as usize {
        return Err(ZipError::TooLarge);
    }
    for (index, (name, _)) in files.iter().enumerate() {
        check_name(name)?;
        if files[..index].iter().any(|(earlier, _)| earlier == name) {
            return Err(ZipError::Duplicate(name.to_string()));
        }
    }
    let size = |value: usize| u32::try_from(value).map_err(|_| ZipError::TooLarge);
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, content) in files {
        let offset = size(out.len())?;
        let (length, crc) = (size(content.len())?, crc32(content));
        // What both records share: version needed, flags, method, time, date, checksum,
        // stored size, original size, name length, extra length.
        let mut common = Vec::with_capacity(26);
        for word in [VERSION, 0, METHOD_STORED, DOS_TIME, DOS_DATE] {
            common.extend_from_slice(&word.to_le_bytes());
        }
        for long in [crc, length, length] {
            common.extend_from_slice(&long.to_le_bytes());
        }
        common.extend_from_slice(&(name.len() as u16).to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes());

        out.extend_from_slice(&LOCAL.to_le_bytes());
        out.extend_from_slice(&common);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(content);

        central.extend_from_slice(&CENTRAL.to_le_bytes());
        central.extend_from_slice(&VERSION.to_le_bytes()); // made by: the same version, no host system
        central.extend_from_slice(&common);
        // Comment length, disk number, internal attributes (u16 each), external attributes (u32).
        central.extend_from_slice(&[0u8; 10]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let (directory_at, directory_size) = (size(out.len())?, size(central.len())?);
    out.extend_from_slice(&central);
    size(out.len() + 22)?;
    out.extend_from_slice(&END.to_le_bytes());
    out.extend_from_slice(&[0u8; 4]); // this disk, the disk the directory starts on
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&directory_size.to_le_bytes());
    out.extend_from_slice(&directory_at.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // no comment
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u16_at(bytes: &[u8], at: usize) -> usize {
        u16::from_le_bytes([bytes[at], bytes[at + 1]]) as usize
    }

    fn u32_at(bytes: &[u8], at: usize) -> usize {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
    }

    /// Reads an archive back the way an unzip program does: from the end record, through
    /// the central directory, to each local header.
    fn read(archive: &[u8]) -> Vec<(String, Vec<u8>)> {
        let end = archive.len() - 22;
        assert_eq!(u32_at(archive, end), END as usize);
        let (count, size, mut at) = (u16_at(archive, end + 10), u32_at(archive, end + 12), u32_at(archive, end + 16));
        assert_eq!(u16_at(archive, end + 8), count);
        assert_eq!(at + size, end);
        let mut files = Vec::new();
        for _ in 0..count {
            assert_eq!(u32_at(archive, at), CENTRAL as usize);
            let (crc, stored, length, name_length) = (u32_at(archive, at + 16), u32_at(archive, at + 20), u32_at(archive, at + 24), u16_at(archive, at + 28));
            assert_eq!((u16_at(archive, at + 10), stored), (METHOD_STORED as usize, length));
            let local = u32_at(archive, at + 42);
            let name = &archive[at + 46..at + 46 + name_length];
            assert_eq!(u32_at(archive, local), LOCAL as usize);
            // The local header repeats the central one from "version needed" on.
            assert_eq!(archive[local + 4..local + 30], archive[at + 6..at + 32]);
            assert_eq!(&archive[local + 30..local + 30 + name_length], name);
            let content = &archive[local + 30 + name_length..local + 30 + name_length + length];
            assert_eq!(crc32(content) as usize, crc);
            files.push((String::from_utf8(name.to_vec()).unwrap(), content.to_vec()));
            at += 46 + name_length;
        }
        assert_eq!(at, end);
        files
    }

    #[test]
    fn checksum_of_the_standard_check_string() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn files_come_back_as_they_went_in() {
        let binary: Vec<u8> = (0..=255u8).cycle().take(70_000).collect();
        let files: [(&str, &[u8]); 4] = [("song.mid", b"MThd"), ("empty.txt", b""), ("notes/README.txt", b"read me\n"), ("big.bin", &binary)];
        let archive = stored(&files).unwrap();
        let back = read(&archive);
        assert_eq!(back.len(), files.len());
        for ((name, content), (back_name, back_content)) in files.iter().zip(&back) {
            assert_eq!((*name, *content), (back_name.as_str(), back_content.as_slice()));
        }
        // The same files give the same bytes: nothing in the archive depends on the clock.
        assert_eq!(stored(&files).unwrap(), archive);
    }

    #[test]
    fn an_archive_of_nothing_is_the_end_record() {
        let archive = stored(&[]).unwrap();
        assert_eq!(archive.len(), 22);
        assert!(read(&archive).is_empty());
    }

    #[test]
    fn names_that_could_escape_or_confuse_are_refused() {
        for name in ["", "/etc/passwd", "../up", "a/../b", "a//b", "a/", "./a", "back\\slash", "tab\there", "caf\u{e9}", "nul\0", "c:drive", "what?", "star*", "a<b", "pipe|", "quote\"", "dot.", "space ", "a./b"] {
            assert_eq!(stored(&[(name, b"x")]), Err(ZipError::Name(name.to_string())), "{name:?}");
        }
        let long = "a".repeat(256);
        assert_eq!(stored(&[(&long, b"x")]), Err(ZipError::Name(long.clone())));
        assert_eq!(stored(&[("a.txt", b"1"), ("a.txt", b"2")]), Err(ZipError::Duplicate("a.txt".to_string())));
    }
}
