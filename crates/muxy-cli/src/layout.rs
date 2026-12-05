use std::error::Error;
use std::ffi::OsString;
use std::io::{self, Write};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::args::Command;
use crate::manage::help;

pub(crate) fn parse(arguments: &[OsString]) -> io::Result<Command> {
    let words: Vec<_> = arguments.iter().map(|word| word.to_str()).collect();
    match words.as_slice() {
        [Some("save"), Some(name)] if !name.starts_with('-') => {
            Ok(Command::Layout("layout.save", (*name).to_owned()))
        }
        [Some("apply"), Some(name)] if !name.starts_with('-') => {
            Ok(Command::Layout("layout.apply", (*name).to_owned()))
        }
        [] | [Some("help" | "--help" | "-h")] => Ok(Command::Usage(help::LAYOUT)),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: muxy layout save|apply <name>",
        )),
    }
}

pub(crate) fn run(verb: &str, name: &str) -> Result<(), Box<dyn Error>> {
    let args = Map::from_iter([("name".to_owned(), json!(name))]);
    let reply = crate::app::call_app(verb, args, false, Duration::ZERO)?;
    if let Some(path) = reply.get("path").and_then(Value::as_str) {
        writeln!(io::stdout(), "{path}")?;
    }
    Ok(())
}
