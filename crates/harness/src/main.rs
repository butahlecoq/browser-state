//! Stdio entry point for the browser-state MCP bridge.

use std::process::ExitCode;

use state_core::projection::FactSet;
use state_harness::ToolServer;

fn main() -> ExitCode {
    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    let trace = arguments.iter().any(|arg| arg == "--trace-material");
    let browse_compat = arguments
        .iter()
        .any(|argument| argument == "--browse-compat");
    let fact_set = match parse_fact_set(
        arguments
            .into_iter()
            .filter(|argument| argument != "--browse-compat" && argument != "--trace-material"),
    ) {
        Ok(fact_set) => fact_set,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };
    let mut server = match ToolServer::launch_with_fact_set(fact_set) {
        Ok(server) => server,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    if browse_compat {
        server.enable_browse_compat();
    }
    if trace {
        server.enable_trace_material();
    }
    match server.run_stdio() {
        Ok(()) => ExitCode::SUCCESS,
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
