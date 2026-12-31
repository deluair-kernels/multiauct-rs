//! Single-good clearing with divisible quantities and proportional rationing.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub price: f64,
    pub quantity: f64,
    pub focal: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Outcome {
    pub price: f64,
    pub quantity: f64,
    pub payment: f64,
    pub revenue: f64,
    pub sold: f64,
}

/// Permutes the scratch buffer. Caller supplies positive finite increments and
/// supply, nonnegative finite prices, and representable aggregate payments.
/// Quantity and payment refer only to the designated focal bidder.
pub fn clear(mut steps: &mut [Step], supply: f64) -> Outcome {
    let mut out = Outcome::default();
    while !steps.is_empty() {
        let pivot = steps[steps.len() / 2].price;
        let (mut hi, mut i, mut lo) = (0, 0, steps.len());
        let (mut above, mut equal, mut focal_equal) = (Outcome::default(), 0., 0.);
        while i < lo {
            let s = steps[i];
            if s.price < pivot {
                lo -= 1;
                while lo > i && steps[lo].price < pivot {
                    lo -= 1;
                }
                steps.swap(i, lo);
                continue;
            }
            if s.price > pivot {
                if i != hi {
                    steps.swap(i, hi);
                }
                hi += 1;
                above.sold += s.quantity;
                let cost = s.quantity * s.price;
                above.revenue += cost;
                if s.focal {
                    above.quantity += s.quantity;
                    above.payment += cost;
                }
            } else {
                equal += s.quantity;
                if s.focal {
                    focal_equal += s.quantity;
                }
            }
            i += 1;
        }
        if hi > 0 && out.sold + above.sold >= supply {
            steps = &mut steps[..hi];
            continue;
        }
        out.sold += above.sold;
        out.revenue += above.revenue;
        out.payment += above.payment;
        out.quantity += above.quantity;
        let filled = out.sold + equal >= supply;
        let take = if filled {
            (supply - out.sold).min(equal)
        } else {
            equal
        };
        let own = focal_equal * (take / equal);
        out.sold += take;
        out.quantity += own;
        out.revenue += take * pivot;
        out.payment += own * pivot;
        if filled {
            out.price = pivot;
            break;
        }
        steps = &mut steps[lo..];
    }
    out
}

/// Clear aligned histograms of incremental demand on a common descending
/// price grid. Inputs use the same numerical conventions as [clear].
#[inline]
pub fn clear_book(prices: &[f64], rivals: &[f64], own: &[f64], supply: f64) -> Outcome {
    assert_eq!(prices.len(), rivals.len());
    assert_eq!(prices.len(), own.len());
    let mut o = Outcome::default();
    for ((&price, &other), &q) in prices.iter().zip(rivals).zip(own) {
        let total = other + q;
        if o.sold + total >= supply {
            let take = supply - o.sold;
            let accepted = q * (take / total);
            o.price = price;
            o.sold = supply;
            o.revenue = price.mul_add(take, o.revenue);
            o.quantity += accepted;
            o.payment = price.mul_add(accepted, o.payment);
            return o;
        }
        o.sold += total;
        o.revenue = price.mul_add(total, o.revenue);
        o.quantity += q;
        o.payment = price.mul_add(q, o.payment);
    }
    o
}
