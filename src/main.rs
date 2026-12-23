mod model;
use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
use model::Model;
use std::{
    io::{self, Read},
    time::Duration,
};
use tokio::sync::Semaphore;
use zbus::{connection, fdo};

const NAME: &str = "io.github.baimocn.Agent1";
const PATH: &str = "/io/github/baimocn/Agent1";
const LIMIT: usize = 32 * 1024;

#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the session D-Bus service
    Serve,
    /// Show the daemon version and model mode
    Status,
    /// Submit one text prompt from stdin
    Ask {
        /// Permit this prompt to be sent to the configured remote provider
        #[arg(long)]
        allow_remote: bool,
    },
}

struct Agent {
    model: Model,
    slots: Semaphore,
}

#[zbus::interface(name = "io.github.baimocn.Agent1")]
impl Agent {
    fn status(&self) -> String {
        format!(
            "baimo-agent {} {:?}",
            env!("CARGO_PKG_VERSION"),
            self.model.mode
        )
    }

    async fn ask(&self, prompt: &str, allow_remote: bool) -> fdo::Result<String> {
        if !self.model.mode.permits("ask", allow_remote) {
            return Err(fdo::Error::AccessDenied(
                "model disabled or remote consent missing".into(),
            ));
        }
        if prompt.trim().is_empty() || prompt.len() > LIMIT {
            return Err(fdo::Error::InvalidArgs(
                "expected 1-32768 bytes of text".into(),
            ));
        }
        let _slot = self
            .slots
            .try_acquire()
            .map_err(|_| fdo::Error::LimitsExceeded("busy".into()))?;
        tokio::time::timeout(Duration::from_secs(45), self.model.ask(prompt))
            .await
            .map_err(|_| fdo::Error::Timeout("model timed out".into()))?
            .map_err(|_| fdo::Error::Failed("model request failed".into()))
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let command = Cli::parse().command;
    if matches!(command, Command::Serve) {
        let service = Agent {
            model: Model::load()?,
            slots: Semaphore::new(2),
        };
        let _bus = connection::Builder::session()?
            .name(NAME)?
            .serve_at(PATH, service)?
            .build()
            .await?;
        tokio::signal::ctrl_c().await?;
        return Ok(());
    }
    let bus = connection::Builder::session()?
        .method_timeout(Duration::from_secs(50))
        .build()
        .await?;
    let proxy = zbus::Proxy::new(&bus, NAME, PATH, NAME).await?;
    let result: String = match command {
        Command::Status => proxy.call("Status", &()).await?,
        Command::Ask { allow_remote } => {
            let mut prompt = String::new();
            io::stdin()
                .take(LIMIT as u64 + 1)
                .read_to_string(&mut prompt)?;
            ensure!(
                !prompt.trim().is_empty() && prompt.len() <= LIMIT,
                "expected 1-32768 bytes of text"
            );
            proxy.call("Ask", &(prompt, allow_remote)).await?
        }
        Command::Serve => unreachable!(),
    };
    let safe: String = result
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    println!("{safe}");
    Ok(())
}
