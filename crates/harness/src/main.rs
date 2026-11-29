//! Stdio entry point for the browser-state MCP bridge.

use std::process::ExitCode;

use state_harness::ToolServer;

fn main() -> ExitCode {
    match ToolServer::launch() {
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
