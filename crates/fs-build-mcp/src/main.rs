//! `fs-build-mcp`: the MCP server of the build queue on stdio.
//!
//! Pattern: Facade – composes the server (fs-mcp `serve`), the build tools (`BuildCalls`), the queue (`fs-build`) and the
//! seat. It is OFF unless a human turns it on (`FS_BUILD_MCP=on`) and gives it the key of its connection
//! (`FS_BUILD_MCP_KEY`); both are stand-ins for the settings `fs.mcp.enabled` and the key store, which arrive with the
//! settings module. READ-ONLY: only `build.result` and `build.list` are offered; the start of a run is `workflow.run` of the workflow module, later. Honest limit: while sessions run as the same OS user, the seat is attribution, not a wall.

mod port;
mod read_only;

use std::io::{stdin, stdout};
use std::process::ExitCode;

use capnp_compiler::mcpgen::rt::Switch;
use fs_build::{DirRunStore, Queue, Settings};
use fs_kernel_interfaces::module::{Actor, Caller, Context};
use fs_kernel_mcp::serve::build::{BuildCalls, Permit, catalog};
use fs_kernel_mcp::serve::{BotSeat, Connection, ConnectionKey, DenyAll, Server, ServerInfo};
use fs_kernel_types::BasicValue as _;
use futures::executor::LocalPool;
use port::QueuePort;

/// On when the human said so in the environment of the process.
struct HumanSwitch(bool);

impl Switch for HumanSwitch {
    fn is_on(&self) -> bool {
        self.0
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("fs-build-mcp: {why}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<(), String> {
    let on = std::env::var("FS_BUILD_MCP").is_ok_and(|v| v == "on");
    let key = std::env::var("FS_BUILD_MCP_KEY")
        .ok()
        .filter(|k| !k.is_empty());
    let settings = Settings::load(
        std::env::var_os("FS_BUILD_SETTINGS")
            .map(std::path::PathBuf::from)
            .as_deref(),
    )
    .map_err(|e| e.to_string())?;
    let store = DirRunStore::open(&settings.runs_dir).map_err(|e| e.to_string())?;
    // The runs are driven on a thread of their own that no request ever joins: a request only looks at the run.
    let driver = Queue::new(
        settings.clone(),
        DirRunStore::open(&settings.runs_dir).map_err(|e| e.to_string())?,
    );
    let queue = Queue::new(settings, store);

    let caller = Caller::Connection {
        system_id: "build-seat".into(),
        system_name: None,
    };
    let person = fs_kernel_types::PersonRef {
        id: fs_kernel_types::Reference::parse("https://freesynergy.net/seats/builder")
            .map_err(|e| format!("{e:?}"))?,
        art: fs_kernel_types::PersonArt::Person,
        abzug: None,
    };
    let seat = BotSeat::of(&Context::from_connection(caller, Actor::Bot, person))
        .map_err(|e| e.to_string())?;
    let permit = Permit::builder().map_err(|e| e.to_string())?;
    let calls = BuildCalls::new(
        QueuePort::new(queue, permit.result_wait_seconds),
        permit,
        seat,
    );
    let info = ServerInfo {
        name: "fs-build-mcp".into(),
        version: env!("CARGO_PKG_VERSION").into(),
    };
    if on {
        std::thread::spawn(move || {
            // The driver must never die quietly: without it no run of the tools is driven again, so the server stops.
            let why = driver
                .serve()
                .err()
                .map_or_else(|| "the driver ended".to_owned(), |e| e.to_string());
            eprintln!("fs-build-mcp: the queue driver stopped: {why}");
            std::process::exit(2);
        });
    }
    // Read-only until the workflow module's `workflow.run` door exists: no tool starts a run (see `read_only`).
    let table = read_only::table()?;
    let server =
        Server::new(calls, table, &catalog(), &HumanSwitch(on), info).map_err(|e| e.to_string())?;
    let connection = match key {
        Some(k) => Connection::keyed(&ConnectionKey::verified(&k)),
        None => Connection::keyless(),
    };
    let server = server.with_access(connection, Box::new(DenyAll));
    server
        .serve(&mut LocalPool::new(), stdin().lock(), stdout().lock())
        .map_err(|e| e.to_string())
}
