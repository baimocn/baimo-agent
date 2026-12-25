use baimo_agent::ipc;
mod model;
use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
use ipc::{LIMIT, NAME, PATH};
use model::Model;
use std::sync::Arc;
use std::{
    io::{self, Read},
    time::Duration,
};
use tokio::io::AsyncReadExt;
use tokio::sync::Semaphore;
use zbus::{connection, fdo};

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
    /// Stream one reply from stdin
    Stream {
        #[arg(long)]
        allow_remote: bool,
    },
    /// Submit one text prompt from stdin
    Ask {
        /// Permit this prompt to be sent to the configured remote provider
        #[arg(long)]
        allow_remote: bool,
    },
}

struct Agent {
    model: Arc<Model>,
    slots: Arc<Semaphore>,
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

    fn destination(&self) -> fdo::Result<(String, bool)> {
        if self.model.mode == model::Mode::Disabled {
            return Err(fdo::Error::AccessDenied("model disabled".into()));
        }
        Ok((
            self.model.target.clone(),
            self.model.mode == model::Mode::Remote,
        ))
    }

    async fn open_stream(
        &self,
        prompt: String,
        target: &str,
        allow_remote: bool,
    ) -> fdo::Result<zbus::zvariant::OwnedFd> {
        if !self.model.mode.permits("ask", allow_remote) || self.model.target != target {
            return Err(fdo::Error::AccessDenied(
                "destination changed or consent missing".into(),
            ));
        }
        if prompt.trim().is_empty() || prompt.len() > LIMIT {
            return Err(fdo::Error::InvalidArgs("invalid prompt".into()));
        }
        let slot = self
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| fdo::Error::LimitsExceeded("busy".into()))?;
        let (mut service, client) =
            tokio::net::UnixStream::pair().map_err(|_| fdo::Error::Failed("socket".into()))?;
        let client = client
            .into_std()
            .map_err(|_| fdo::Error::Failed("socket".into()))?;
        let model = self.model.clone();
        tokio::spawn(async move {
            let _slot = slot;
            let (mut rx, mut tx) = service.split();
            let mut byte = [0];
            // The client closes its private endpoint to cancel, even before the first token.
            tokio::select! {
                _ = rx.read(&mut byte) => (),
                _ = tokio::time::timeout(Duration::from_secs(185),model.stream(&prompt,&mut tx)) => (),
            }
        });
        Ok(std::os::fd::OwnedFd::from(client).into())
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
            model: Arc::new(Model::load()?),
            slots: Arc::new(Semaphore::new(2)),
        };
        let _bus = connection::Builder::session()?
            .name(NAME)?
            .serve_at(PATH, service)?
            .build()
            .await?;
        tokio::signal::ctrl_c().await?;
        return Ok(());
    }
    let proxy = ipc::proxy().await?;
    if let Command::Stream { allow_remote } = command {
        use std::io::Write;
        let (target, _): (String, bool) = proxy.call("Destination", &()).await?;
        let mut prompt = String::new();
        io::stdin()
            .take(LIMIT as u64 + 1)
            .read_to_string(&mut prompt)?;
        let mut stream = ipc::stream(&prompt, &target, allow_remote).await?;
        while let Some(text) = stream.next().await? {
            print!(
                "{}",
                text.chars()
                    .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
                    .collect::<String>()
            );
            io::stdout().flush()?;
        }
        println!();
        return Ok(());
    }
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
        Command::Serve | Command::Stream { .. } => unreachable!(),
    };
    let safe: String = result
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    println!("{safe}");
    Ok(())
}
