//! Auction allocation, valuation bounds and equilibrium bidding.
//!
//! Two risk-neutral uniform bidders with no reserve:
//! ```
//! use multiauct_core::fpsb::{solve, Input};
//! let sale = solve(Input {
//!     powers: vec![1., 1.], reserve: 0., procurement: false,
//!     ring: vec![], optimize: false, steps: 512,
//! })?;
//! assert!((sale.competitive.expected_payment - 1./3.).abs() < 1e-9);
//! # Ok::<(), String>(())
//! ```
pub type Result<T> = std::result::Result<T, String>;
pub mod book;
pub mod clear;
pub mod fpsb;
pub mod multi;
pub mod package;
pub mod regression;
