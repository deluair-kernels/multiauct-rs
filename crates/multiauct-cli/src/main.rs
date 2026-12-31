use multiauct_core::{book::Panel, fpsb, multi, package, regression, Result};
use serde::{de::DeserializeOwned, Serialize};
use std::io;

const USAGE: &str = "usage: multiauct {multi|package|fpsb|book FILE|schedules FILE KEY|multi-csv FILE KEY|regress FILE}";

fn read<I: DeserializeOwned>() -> Result<I> {
    serde_json::from_reader(io::stdin().lock()).map_err(|e| e.to_string())
}

fn print(output: impl Serialize) -> Result<()> {
    serde_json::to_writer(io::stdout().lock(), &output).map_err(|e| e.to_string())?;
    println!();
    Ok(())
}

fn dispatch(args: &[String]) -> Result<()> {
    match args {
        [cmd, file] if cmd == "regress" => print(regression::regress(file, read()?)?),
        [cmd] if cmd == "multi" => print(multi::solve(read()?)?),
        [cmd] if cmd == "package" => print(package::solve(read()?)?),
        [cmd] if cmd == "fpsb" => print(fpsb::solve(read()?)?),
        [cmd, file] if cmd == "book" => print(Panel::read(file)?.summary()?),
        [cmd, file, key] if cmd == "schedules" => print(Panel::read(file)?.schedules(key)?),
        [cmd, file, key] if cmd == "multi-csv" => {
            let mut options: serde_json::Map<String, serde_json::Value> = read()?;
            if options.contains_key("supply") || options.contains_key("bids") {
                return Err("multi-csv obtains supply and bids from FILE".into());
            }
            let book = Panel::read(file)?.schedules(key)?;
            options.insert("supply".into(), book.supply.into());
            options.insert("bids".into(), serde_json::json!(book.bids));
            let i = serde_json::from_value(options.into()).map_err(|e| e.to_string())?;
            print(multi::solve(i)?)
        }
        _ => Err(USAGE.into()),
    }
}

fn main() {
    if let Err(e) = dispatch(&std::env::args().skip(1).collect::<Vec<_>>()) {
        eprintln!("{e}");
        std::process::exit(2)
    }
}
