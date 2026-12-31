use multiauct_core::book::Panel;
use std::{hint::black_box, time::Instant};
fn main() {
    let panel = Panel::read("data/clock_bids.csv.gz").unwrap();
    let replay = panel
        .prepare(&std::fs::read("target/counts.bin").unwrap())
        .unwrap();
    let workers = std::env::args().nth(1).unwrap().parse().unwrap();
    black_box(replay.parallel_totals(workers));
    for _ in 0..9 {
        let t = Instant::now();
        let [sold, u, d] = black_box(&replay).parallel_totals(workers);
        println!("{} {sold} {u} {d}", t.elapsed().as_nanos());
    }
}
