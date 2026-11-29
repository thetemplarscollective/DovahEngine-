//! Dev tooling: list BSA members matching a substring.
//! Usage: cargo run -p dovah-hkx --example list -- <bsa> <substring> [limit]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bsa = dovah_bsa::BsaArchive::open(&args[1]).expect("open bsa");
    let needle = args[2].to_lowercase();
    let limit: usize = args.get(3).map(|s| s.parse().unwrap()).unwrap_or(40);
    let mut n = 0;
    for name in bsa.list() {
        if name.to_lowercase().contains(&needle) {
            println!("{name}");
            n += 1;
            if n >= limit {
                break;
            }
        }
    }
    eprintln!("({n} shown, {} total in archive)", bsa.len());
}
