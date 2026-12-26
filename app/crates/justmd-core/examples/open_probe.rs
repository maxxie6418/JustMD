//! Release-mode timings for the Markdown part of opening a file (no UI).
use justmd_core::{disk::DiskSnapshot, document::DocumentSession};
use std::{env, path::Path, time::Instant};

fn main() {
    println!("bytes,run,read_hash_us,decode_us,session_us,preview_us,total_us");
    for arg in env::args_os().skip(1) {
        let path = Path::new(&arg);
        let size = path.metadata().unwrap().len();
        for run in 0..=20 {
            let start = Instant::now();
            let snapshot = DiskSnapshot::read(path).unwrap();
            let read = Instant::now();
            let file = snapshot.markdown().unwrap();
            let decoded = Instant::now();
            let session = DocumentSession::new(path.to_owned(), file);
            let indexed = Instant::now();
            let preview = session.preview_layout();
            let end = Instant::now();
            assert!(preview.first_html.contains("JustMD Probe"));
            if run > 0 {
                println!(
                    "{size},{run},{},{},{},{},{}",
                    (read - start).as_micros(),
                    (decoded - read).as_micros(),
                    (indexed - decoded).as_micros(),
                    (end - indexed).as_micros(),
                    (end - start).as_micros()
                );
            }
        }
    }
}
