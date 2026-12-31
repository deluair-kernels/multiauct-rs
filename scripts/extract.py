"""Rebuild the positive simple-bid extract from the original FCC ZIP."""

import csv
import gzip
import hashlib
import io
import sys
import zipfile
from pathlib import Path

archive = Path(sys.argv[1])
if (
    hashlib.sha256(archive.read_bytes()).hexdigest()
    != "37c6ec17283885707dda0a40aef8a31bddd42b3737dc327803875e5d51c7dc97"
):
    raise ValueError("unexpected Auction 107 archive")
with zipfile.ZipFile(archive) as z:
    bids = csv.DictReader(io.TextIOWrapper(z.open("clock_bids.csv")))
    rows = [
        (
            f"{int(b['round']):03}-{b['market_number']}-{b['category']}",
            b["frn"],
            int(b["supply"]),
            int(b["bid_amount"]),
            int(b["quantity"]),
        )
        for b in bids
        if b["bid_type"] == "Simple" and int(b["quantity"]) > 0
    ]
rows.sort(key=lambda b: (b[0], -b[3], b[1]))
with open("data/clock_bids.csv.gz", "wb") as out:
    with gzip.GzipFile(filename="", fileobj=out, mode="wb", mtime=0) as f:
        with io.TextIOWrapper(f, encoding="ascii", newline="") as text:
            writer = csv.writer(text, lineterminator="\n")
            writer.writerow(["auction", "bidder", "supply", "price", "quantity"])
            writer.writerows(rows)
