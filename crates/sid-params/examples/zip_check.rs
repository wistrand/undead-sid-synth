//! Writes a small stored ZIP archive to the path given, to try real unzip programs on:
//!
//! ```sh
//! cargo run -p sid-params --example zip_check -- /tmp/check.zip && unzip -t /tmp/check.zip
//! ```

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: zip_check OUT.zip");
        std::process::exit(2);
    };
    let binary: Vec<u8> = (0..=255u8).cycle().take(70_000).collect();
    let files: [(&str, &[u8]); 4] = [("song.mid", b"MThd"), ("empty.txt", b""), ("notes/README.txt", b"read me\n"), ("big.bin", &binary)];
    let archive = sid_params::zip::stored(&files).expect("names are valid");
    std::fs::write(&path, archive).expect("write the archive");
}
