//! Dev tooling: extract members from a BSA into a directory so the
//! HKX bytes can be inspected while developing the reader.
//!
//! Usage: cargo run -p dovah-hkx --example extract -- <bsa> <outdir> <member>...

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bsa_path = &args[1];
    let outdir = PathBuf::from(&args[2]);
    std::fs::create_dir_all(&outdir).unwrap();
    let mut bsa = dovah_bsa::BsaArchive::open(bsa_path).expect("open bsa");
    for member in &args[3..] {
        let data = bsa.extract(member).expect("extract member");
        let flat = member.replace('\\', "_").replace('/', "_");
        let out = outdir.join(flat);
        std::fs::write(&out, &data).unwrap();
        println!("{} -> {} ({} bytes)", member, out.display(), data.len());
    }
}
