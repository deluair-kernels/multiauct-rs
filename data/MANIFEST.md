# Public data inventory

Counts exclude headers. Hashes are SHA-256 of the exact files, including gzip framing where applicable. Snapshot taken 2026-12-31.

| File | Vintage | Rows | Columns | SHA-256 |
|---|---|---:|---:|---|
| clock_bids.csv.gz | FCC Auction 107 clock phase, 2020-12-08 through 2021-01-15 | 130441 | 5 | 56372dfbf7a0b00eef838c679e50755e5ffeeacf915306dc50a9e51e853e6ced |
| blp_products.csv | Berry, Levinsohn & Pakes (1995), US cars, model years 1971–1990 | 2217 | 33 | d203985e5caf6fbcf518ef4ca81748b06f749a3822277dddf8e77bc004859a01 |

## FCC 3.7 GHz spectrum

[Public Reporting System](https://auctiondata.fcc.gov/public/projects/auction107) · [clock bids ZIP](https://auctiondata.fcc.gov/public/projects/auction107/static_files/clock_bids.zip/download) · [field definitions](https://auctiondata.fcc.gov/public/projects/auction107/static_files/auction_107_prs_file_formats.pdf/download).

The source ZIP has SHA-256 `37c6ec17283885707dda0a40aef8a31bddd42b3737dc327803875e5d51c7dc97`. Its clock_bids.csv contains 134,912 rows and 20 columns. Exclude 1,102 Switch records and 3,369 zero-quantity Simple records. Keep all 97 rounds, 406 markets, 44 distinct participating FRNs in the extract. Form auction keys from zero-padded round, market_number and category. Preserve frn as bidder text with leading zeros, supply and quantity in blocks, and bid_amount as price in dollars. Sort by key, descending price and FRN. The extract has one row per positive simple bidder per book. SHA-256 of the uncompressed projection is `9aee166d528d1e94dbb4749731a6033f0bd2ca15d8926104a34bd292b08af720`.

Run from the repository root with Python 3.12. Compression can differ between zlib versions.

```sh
curl -fLsS https://auctiondata.fcc.gov/public/projects/auction107/static_files/clock_bids.zip/download -o target/clock_bids.zip
python3 scripts/extract.py target/clock_bids.zip
```

The static exercise treats each reported quantity as a standalone bid at its reported price. Repeated rounds refer to the same spectrum. Neither replay revenue nor sums of quantities across books measure final FCC proceeds or allocations.

## Automobile products

Copied byte-for-byte from `/tmp/sota-data/blp_products.csv`. Verified the same digest against the [PyBLP distribution CSV](https://raw.githubusercontent.com/jeffgortmaker/pyblp/master/pyblp/data/blp_products.csv). The upstream branch may move, so use the committed snapshot to reproduce the estimates. No transformation or imputation. The panel supplies a separate descriptive price regression, with market_ids as year clusters. Product shares and prices are never treated as auction bids.
