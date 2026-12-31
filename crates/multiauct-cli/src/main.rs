use multiauct_core::{fpsb, multi, package, Result};
use serde::{de::DeserializeOwned, Serialize};
use std::io;
fn run<I: DeserializeOwned, O: Serialize>(solve: fn(I) -> Result<O>) -> Result<()> {
    let input = serde_json::from_reader(io::stdin().lock()).map_err(|e| e.to_string())?;
    let result = solve(input)?;
    serde_json::to_writer(io::stdout().lock(), &result).map_err(|e| e.to_string())?;
    println!();
    Ok(())
}
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = match args.as_slice() {
        [cmd] if cmd == "multi" => run(multi::solve),
        [cmd] if cmd == "package" => run(package::solve),
        [cmd] if cmd == "fpsb" => run(fpsb::solve),
        _ => Err("usage: multiauct {multi|package|fpsb} < input.json".into()),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(2)
    }
}
