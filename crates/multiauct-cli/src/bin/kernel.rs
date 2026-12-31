use multiauct_core::clear::{clear, clear_book, Step};
use std::{hint::black_box, time::Instant};
#[inline(never)]
fn sweep<const BOOK: bool>() -> [f64; 5] {
    let mut sums = [0.; 5];
    let mut steps = [Step {
        price: 0.,
        quantity: 1.,
        focal: false,
    }; 32];
    let prices: [f64; 23] = std::array::from_fn(|i| (23 - i) as f64);
    for k in 0..65536u32 {
        let o = if BOOK {
            let mut other = [0.; 23];
            let mut own = [0.; 23];
            for i in 0..4 {
                let start = (15 - ((k >> (4 * i)) & 15)) as usize;
                let column = if i == 0 { &mut own } else { &mut other };
                for q in &mut column[start..start + 8] {
                    *q += 1.;
                }
            }
            clear_book(&prices, &other, &own, 15.)
        } else {
            for (i, schedule) in steps.as_chunks_mut::<8>().0.iter_mut().enumerate() {
                let top = 8 + ((k >> (4 * i)) & 15);
                for (j, s) in schedule.iter_mut().enumerate() {
                    s.price = (top - j as u32) as f64;
                    s.focal = i == 0;
                }
            }
            clear(&mut steps, 15.)
        };
        for (x, val) in sums.iter_mut().zip([
            o.price,
            o.sold,
            o.revenue,
            12. * o.quantity,
            12. * o.payment,
        ]) {
            *x += val;
        }
    }
    sums
}
fn measure<const BOOK: bool>() {
    black_box(sweep::<BOOK>());
    for _ in 0..9 {
        let start = Instant::now();
        let sums = black_box(sweep::<BOOK>());
        println!(
            "{} {} {} {} {} {}",
            start.elapsed().as_nanos(),
            sums[0],
            sums[1],
            sums[2],
            sums[3],
            sums[4]
        );
    }
}

fn main() {
    measure::<false>();
    measure::<true>();
}
