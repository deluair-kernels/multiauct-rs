//! Static price-taking replays. Integer ticks and lots, with exact aggregate checksums.
use crate::Result;
use serde::Serialize;
use std::{collections::BTreeMap, fs::File, io::Read};

pub(crate) fn reader(path: &str) -> Result<csv::Reader<Box<dyn Read>>> {
    let f = File::open(path).map_err(|e| format!("{path}: {e}"))?;
    let r: Box<dyn Read> = if path.ends_with(".gz") {
        Box::new(flate2::read::MultiGzDecoder::new(f))
    } else {
        Box::new(f)
    };
    Ok(csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(r))
}
pub(crate) fn columns(r: &mut csv::Reader<Box<dyn Read>>, names: &[&str]) -> Result<Vec<usize>> {
    let h = r.headers().map_err(|e| e.to_string())?;
    names
        .iter()
        .map(|name| {
            let mut it = h.iter().enumerate().filter(|(_, v)| v == name);
            let (idx, _) = it.next().ok_or_else(|| format!("missing column {name}"))?;
            if it.next().is_some() {
                return Err(format!("duplicate column {name}"));
            }
            Ok(idx)
        })
        .collect()
}
pub(crate) fn missing(v: &str) -> bool {
    matches!(v, "" | ".")
        || ["nan", "na", "n/a", "null"]
            .iter()
            .any(|s| v.eq_ignore_ascii_case(s))
}

#[derive(Debug)]
struct Bid {
    bidder: String,
    price: u32,
    quantity: u32,
}
#[derive(Default, Debug)]
struct Book {
    supply: u32,
    bids: Vec<Bid>,
}
#[derive(Default, Debug)]
pub struct Panel {
    books: BTreeMap<String, Book>,
    skipped: usize,
}
#[derive(Serialize, Default, Debug)]
pub struct Summary {
    pub books: usize,
    pub rows: usize,
    pub dropped: usize,
    pub undersubscribed: usize,
    pub demand: u64,
    pub capacity: u64,
    pub sold: u64,
    pub uniform: u64,
    pub discriminatory: u64,
}
#[derive(Serialize)]
pub struct Schedules {
    pub supply: u32,
    pub bidders: Vec<String>,
    pub bids: Vec<Vec<[u32; 2]>>,
}
impl Panel {
    /// Missing fields drop individual rows. Malformed records and inconsistent supply fail.
    pub fn read(path: &str) -> Result<Self> {
        let mut r = reader(path)?;
        let c = columns(
            &mut r,
            &["auction", "bidder", "supply", "price", "quantity"],
        )?;
        let mut out = Self::default();
        for (k, row) in r.records().enumerate() {
            let row = row.map_err(|e| e.to_string())?;
            if c.iter().any(|&j| missing(&row[j])) {
                out.skipped += 1;
                continue;
            }
            let number = |j: usize| {
                row[c[j]]
                    .parse::<u32>()
                    .map_err(|_| format!("invalid unsigned integer on record {}", k + 1))
            };
            let (supply, price, quantity) = (number(2)?, number(3)?, number(4)?);
            let book = out.books.entry(row[c[0]].to_string()).or_default();
            if supply == 0 || quantity == 0 || (book.supply != 0 && book.supply != supply) {
                return Err(format!(
                    "invalid quantity or inconsistent supply on record {}",
                    k + 1
                ));
            }
            book.supply = supply;
            book.bids.push(Bid {
                bidder: row[c[1]].to_string(),
                price,
                quantity,
            });
        }
        if out.books.is_empty() {
            return Err("no complete bids".into());
        }
        for book in out.books.values_mut() {
            book.bids
                .sort_unstable_by(|a, b| b.price.cmp(&a.price).then(a.bidder.cmp(&b.bidder)));
        }
        Ok(out)
    }
    pub fn schedules(&self, key: &str) -> Result<Schedules> {
        let book = self.books.get(key).ok_or("unknown auction")?;
        let mut by_bidder: BTreeMap<String, Vec<[u32; 2]>> = BTreeMap::new();
        for b in &book.bids {
            let steps = by_bidder.entry(b.bidder.clone()).or_default();
            if let Some(last) = steps.last_mut().filter(|s| s[0] == b.price) {
                last[1] = last[1].checked_add(b.quantity).ok_or("step overflow")?;
            } else {
                steps.push([b.price, b.quantity])
            }
        }
        let (bidders, bids) = by_bidder.into_iter().unzip();
        Ok(Schedules {
            supply: book.supply,
            bidders,
            bids,
        })
    }
    pub fn summary(&self) -> Result<Summary> {
        let mut s = Summary {
            books: self.books.len(),
            dropped: self.skipped,
            ..Summary::default()
        };
        for book in self.books.values() {
            s.capacity += book.supply as u64;
            s.rows += book.bids.len();
            let mut left = book.supply;
            for bid in &book.bids {
                s.demand += bid.quantity as u64;
                let take = left.min(bid.quantity);
                left -= take;
                s.sold += take as u64;
                s.discriminatory = s
                    .discriminatory
                    .checked_add(take as u64 * bid.price as u64)
                    .ok_or("aggregate payment overflow")?;
                if take > 0 && left == 0 {
                    s.uniform += bid.price as u64 * book.supply as u64
                }
            }
            s.undersubscribed += usize::from(left > 0);
        }
        Ok(s)
    }
    /// Row-major multiplicities, in auction then descending price then bidder order.
    /// A draw resamples as many bidders as observed in each one-step book.
    pub fn prepare(&self, counts: &[u8]) -> Result<Replay> {
        let mut r = Replay::default();
        let (blocks, remainder) = counts.as_chunks::<LANES>();
        let mut draws = blocks.iter();
        let mut limit = 0u128;
        for b in self.books.values() {
            let mut seen = std::collections::HashSet::new();
            let mut total = [0usize; LANES];
            for bid in &b.bids {
                if !seen.insert(&bid.bidder) {
                    return Err("bootstrap replay needs one row per bidder".into());
                }
                let row = draws.next().ok_or("short multiplicity buffer")?;
                let mut demand = [0; LANES];
                for ((q, t), &m) in demand.iter_mut().zip(&mut total).zip(row) {
                    *t += m as usize;
                    *q = bid
                        .quantity
                        .checked_mul(m.into())
                        .ok_or("demand overflow")?;
                }
                r.steps.push((bid.price, demand));
            }
            if total.iter().any(|&n| n != b.bids.len()) {
                return Err("invalid draw size".into());
            }
            limit += b.supply as u128 * b.bids[0].price.max(1) as u128 * LANES as u128;
            r.ends.push((r.steps.len(), b.supply));
        }
        if limit > u64::MAX as u128 || draws.len() != 0 || !remainder.is_empty() {
            return Err("replay overflow or excess counts".into());
        }
        Ok(r)
    }
}
pub const LANES: usize = 32;
#[derive(Default)]
pub struct Replay {
    steps: Vec<(u32, [u32; LANES])>,
    ends: Vec<(usize, u32)>,
}
impl Replay {
    /// Sum sold lots, uniform and discriminatory revenue over all books and draws.
    #[inline(never)]
    pub fn totals(&self) -> [u64; 3] {
        self.range(0, self.ends.len())
    }
    /// Contiguous books, private accumulators, deterministic integer reduction.
    pub fn parallel_totals(&self, workers: usize) -> [u64; 3] {
        let n = self.ends.len();
        let workers = workers.clamp(1, n.clamp(1, 64));
        if workers == 1 {
            return self.totals();
        }
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..workers - 1)
                .map(|i| scope.spawn(move || self.range(n * i / workers, n * (i + 1) / workers)))
                .collect();
            let mut s = self.range(n * (workers - 1) / workers, n);
            for h in handles {
                for (a, b) in s.iter_mut().zip(h.join().expect("worker failed")) {
                    *a += b
                }
            }
            s
        })
    }
    fn range(&self, first: usize, last: usize) -> [u64; 3] {
        let mut start = if first == 0 {
            0
        } else {
            self.ends[first - 1].0
        };
        const TILE: usize = 8;
        let mut sold = [0u64; TILE];
        let mut uniform = [0u64; TILE];
        let mut pay = [0u64; TILE];
        for &(end, supply) in &self.ends[first..last] {
            for offset in (0..LANES).step_by(TILE) {
                let mut left = [supply; TILE];
                let mut price = [0u32; TILE];
                for &(p, ref q) in &self.steps[start..end] {
                    for k in 0..TILE {
                        let take = left[k].min(q[offset + k]);
                        left[k] -= take;
                        price[k] = if take != 0 { p } else { price[k] };
                        pay[k] += p as u64 * take as u64;
                    }
                }
                for k in 0..TILE {
                    sold[k] += (supply - left[k]) as u64;
                    uniform[k] += supply as u64 * (if left[k] == 0 { price[k] } else { 0 }) as u64;
                }
            }
            start = end;
        }
        [sold, uniform, pay].map(|v| v.iter().sum())
    }
}
