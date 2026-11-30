//! Stdio entry point for the browser-state MCP bridge.

use std::process::ExitCode;

use state_core::projection::FactSet;
use state_harness::ToolServer;

fn main() -> ExitCode {
    let fact_set = match parse_fact_set(std::env::args().skip(1)) {
        Ok(fact_set) => fact_set,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };
    match ToolServer::launch_with_fact_set(fact_set) {
        Ok(mut server) => match server.run_stdio() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn parse_fact_set(arguments: impl Iterator<Item = String>) -> Result<FactSet, String> {
    let mut arguments = arguments;
    let mut fact_set = FactSet::Full;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--fact-set" => {
                fact_set = match arguments.next().as_deref() {
                    Some("full") => FactSet::Full,
                    Some("decision") => FactSet::Decision,
                    Some(other) => return Err(format!("unknown fact set {other}")),
                    None => return Err("--fact-set needs full or decision".to_owned()),
                };
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(fact_set)
}
