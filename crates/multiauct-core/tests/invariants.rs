use multiauct_core::{
    clear::{clear, clear_book, Step},
    fpsb, multi,
    package::{self, Bid, Bidder, Rule},
};

#[test]
fn partition_agrees_with_ranked_book() {
    for code in 0..4096 {
        let mut own = [0.; 4];
        let mut rivals = [0.; 4];
        let prices = [3., 2., 1., 0.];
        let mut steps = Vec::new();
        for j in 0..6 {
            let k = (code >> (j * 2)) & 3;
            let quantity = (1 + j % 3) as f64 * 0.25;
            let focal = j % 2 == 0;
            if focal {
                own[k] += quantity
            } else {
                rivals[k] += quantity
            }
            steps.push(Step {
                price: prices[k],
                quantity,
                focal,
            });
        }
        for supply in [0.25, 1.5, 2.75, 3., 4.] {
            let a = clear(&mut steps, supply);
            let b = clear_book(&prices, &rivals, &own, supply);
            assert_eq!((a.sold, a.price, a.revenue), (b.sold, b.price, b.revenue));
            assert!(
                (a.quantity - b.quantity).abs() < 1e-12 && (a.payment - b.payment).abs() < 1e-12
            );
        }
    }
}

#[test]
fn exact_multistep_fills() {
    // Two rival draws. Zero, one or two high rivals with masses 1/4, 1/2, 1/4.
    let out = multi::solve(multi::Input {
        bids: vec![vec![[5., 1.], [3., 1.]], vec![[6., 1.]], vec![[2., 2.]]],
        supply: 2.,
        focal: 0,
        format: multi::Format::Uniform,
        tick: 1.,
        delta: 1.,
        cap: 10.,
        draws: 0,
        bootstrap: 10,
        seed: 42,
    })
    .unwrap();
    assert_eq!(out.expected_focal_fills, [0.75, 0.25]);
    assert_eq!(out.profiles_per_fit, 3);
    assert_eq!(out.realized_quantities, [1., 1., 0.]);
    assert_eq!(out.uniform.revenue, 10.);
    assert_eq!(out.discriminatory.revenue, 11.);
}

#[test]
fn independent_package_markets() {
    let single = |quantities, value| Bidder {
        rule: Rule::Xor,
        bids: vec![Bid { quantities, value }],
    };
    let out = package::solve(package::Input {
        supply: vec![1, 1, 1],
        bidders: vec![
            single(vec![1, 0, 0], 20),
            single(vec![0, 0, 1], 13),
            single(vec![0, 1, 0], 20),
            single(vec![1, 1, 0], 30),
            single(vec![0, 0, 1], 9),
            single(vec![2, 0, 0], 80),
        ],
    })
    .unwrap();
    assert_eq!(out.components, 3);
    assert_eq!(out.welfare, 53);
    assert_eq!(out.vcg, [10, 9, 10, 0, 0, 0]);
    for (p, v) in out.core.iter().zip([15., 9., 15., 0., 0., 0.]) {
        assert!((p - v).abs() < 1e-8)
    }
    assert!((out.core_revenue - 39.).abs() < 1e-8);
}

#[test]
fn reserve_and_ring_mesh_refinement() {
    let solve = |steps| {
        fpsb::solve(fpsb::Input {
            powers: vec![1., 1., 1.],
            reserve: 0.7,
            procurement: true,
            ring: vec![1, 2],
            optimize: false,
            steps,
        })
        .unwrap()
        .ring
        .unwrap()
    };
    let a = solve(128);
    let b = solve(512);
    assert!(b.max_grid_regret < 1e-6);
    assert!((a.expected_payment - b.expected_payment).abs() < 1e-5);
    assert!((b.trade_probability - 0.973).abs() < 1e-12);
}
