//! `fs-build`: ask the queue for a build, read a run, list the runs.
//!
//! Pattern: Facade – a short caller over the library; no logic of its own beyond reading the arguments.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use fs_build::{
    DirRunStore, Error, PackageName, Queue, Rendering, RunId, RunState, RunStore as _, Settings,
    What, Words,
};

#[derive(Parser)]
#[command(
    name = "fs-build",
    about = "The FreeSynergy build queue: one answer with every diagnostic"
)]
struct Cli {
    /// Settings file that replaces the defaults key by key.
    #[arg(long, env = "FS_BUILD_SETTINGS")]
    settings: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Ask for a run (and, with --wait, drive the queue until it is done and print the answer).
    Run {
        /// Wait for the end and print the answer.
        #[arg(long)]
        wait: bool,
        /// 0 = first, 9 = last.
        #[arg(long, default_value_t = 5)]
        priority: u8,
        /// Who asks (shown in the list).
        #[arg(long = "as", env = "FS_BUILD_ASKED_BY")]
        asked_by: Option<String>,
        /// The repo folder.
        repo: PathBuf,
        /// check, clippy or build.
        what: String,
        /// Packages (`-p`); none = the workspace.
        #[arg(short = 'p', long = "package")]
        packages: Vec<String>,
        /// A cargo config file for this run (`cargo --config <file>`), a file below the allowed folder; for example the
        /// `.fs/ci-patch.toml` of a patch-only head.
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Print the answer of a run.
    Result {
        /// The run id.
        run: String,
    },
    /// List the runs, oldest first.
    List,
    /// Drive the queue until stopped (a standing service).
    Serve,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let words = Words::builtin();
    match go(cli, &words) {
        Ok(code) => code,
        Err(Error::Refused(why)) => {
            eprintln!("{}: {}", words.say("refused"), words.say(why));
            ExitCode::from(2)
        }
        Err(Error::UnknownRun) => {
            eprintln!("{}", words.say("unknown-run"));
            ExitCode::from(2)
        }
        Err(e) => {
            eprintln!("{}: {e}", words.say("failed"));
            ExitCode::from(2)
        }
    }
}

fn go(cli: Cli, words: &Words) -> fs_build::Result<ExitCode> {
    let settings = Settings::load(cli.settings.as_deref())?;
    let store = DirRunStore::open(&settings.runs_dir)?;
    let queue = Queue::new(settings, store);
    let show = Rendering::new(words);
    match cli.command {
        Command::Run {
            wait,
            priority,
            asked_by,
            repo,
            what,
            packages,
            config,
        } => {
            let what = What::parse(&what).ok_or(Error::Refused("refused-what"))?;
            let packages = packages
                .iter()
                .map(|p| PackageName::parse(p))
                .collect::<fs_build::Result<Vec<_>>>()?;
            let asked_by = asked_by.unwrap_or_else(|| format!("process {}", std::process::id()));
            let run = queue.ask_with_config(
                &repo,
                what,
                packages,
                &asked_by,
                priority,
                config.as_deref(),
            )?;
            if !wait {
                println!("{}", run.id.as_str());
                return Ok(ExitCode::SUCCESS);
            }
            let run = queue.wait(&run.id)?;
            print!("{}", show.answer(&run));
            Ok(if run.state == RunState::Done {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        Command::Result { run } => {
            let run = queue.store().get(&RunId::parse(&run)?)?;
            print!("{}", show.answer(&run));
            Ok(ExitCode::SUCCESS)
        }
        Command::List => {
            let runs = queue.store().list()?;
            if runs.is_empty() {
                println!("{}", words.say("no-runs"));
            }
            for run in &runs {
                println!("{}", show.line(run));
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Serve => {
            queue.serve()?;
            Ok(ExitCode::SUCCESS)
        }
    }
}
